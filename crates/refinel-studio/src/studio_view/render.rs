use super::*;

impl StudioView {
    pub(super) fn raw_animation_ms(&self) -> f64 {
        self.animation_clock_start.elapsed().as_secs_f64() * 1000.0
    }

    pub(super) fn effective_animation_ms(&self, raw_ms: f64) -> f64 {
        let base = if self.animation_paused {
            self.animation_paused_at_raw_ms.unwrap_or(raw_ms)
        } else {
            raw_ms
        };
        (base - self.animation_paused_total_ms).max(0.0)
    }

    pub(super) fn sync_animation_clock_now(&mut self) {
        let raw = self.raw_animation_ms();
        self.animation_now_ms = self.effective_animation_ms(raw);
    }

    pub(super) fn sync_ticks_paused(&mut self) {
        let paused = self.client.is_edit_mode() || self.animation_paused;
        if self.last_ticks_paused != Some(paused) {
            self.last_ticks_paused = Some(paused);
            self.backend.send(ClientMessage::SetTickPaused { paused });
        }
    }

    pub(super) fn pause_animation(&mut self) {
        if !self.animation_paused {
            let raw = self.raw_animation_ms();
            self.animation_paused = true;
            self.animation_paused_at_raw_ms = Some(raw);
            self.animation_now_ms = self.effective_animation_ms(raw);
        }
    }

    pub(super) fn resume_animation(&mut self) {
        if self.animation_paused {
            let raw = self.raw_animation_ms();
            if let Some(paused_at) = self.animation_paused_at_raw_ms.take() {
                self.animation_paused_total_ms += (raw - paused_at).max(0.0);
            }
            self.animation_paused = false;
            self.animation_now_ms = self.effective_animation_ms(raw);
        }
    }

    pub(super) fn replay_node_animation(&mut self, node_id: &str) {
        self.resume_animation();
        self.reset_node_animation(node_id);
    }

    pub(super) fn update_animation_clock(&mut self, _cx: &mut Context<Self>) -> bool {
        let raw_ms = self.raw_animation_ms();
        let now_ms = self.effective_animation_ms(raw_ms);
        self.animation_now_ms = now_ms;
        let Some(snapshot) = self.client.snapshot.as_ref() else {
            return false;
        };
        let has_live_overrides = !self.client.live_node_overrides.is_empty()
            || !self.client.live_style_overrides.is_empty()
            || !self.client.live_state_overrides.is_empty()
            || !self.client.remote_preview.node_overrides.is_empty();
        let mut animated_active = false;
        let mut stack: Vec<&refinel_core::RenderNode> = vec![&snapshot.tree];
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        while let Some(node) = stack.pop() {
            if !self.animation_paused && node.kind == "spinner" {
                animated_active = true;
            }
            let might_have_anim = has_live_overrides
                || node.kind == "progress"
                || node.props.iter().any(|p| {
                    p.name == "animate" || p.name == "keyframes" || p.name == "animate-on"
                })
                || node.states.iter().any(|s| {
                    s.props.iter().any(|p| {
                        p.name == "animate" || p.name == "keyframes" || p.name == "animate-on"
                    })
                });
            if might_have_anim {
                let props = self.client.effective_props(node);
                if !self.animation_paused && node.kind == "progress" && !props.contains_key("value")
                {
                    animated_active = true;
                }
                if let Some(spec) = canvas_view::animation_spec_from_props(&props) {
                    let triggered = props.contains_key("animate-on");
                    let start = if triggered && !self.animation_node_starts.contains_key(&node.id) {
                        None
                    } else {
                        Some(
                            *self
                                .animation_node_starts
                                .entry(node.id.clone())
                                .or_insert(now_ms),
                        )
                    };
                    seen.insert(node.id.as_str());
                    if !self.animation_paused
                        && let Some(start) = start
                    {
                        let elapsed = (now_ms - start).max(0.0) as f32;
                        if !spec.evaluate(elapsed).finished {
                            animated_active = true;
                        }
                    }
                }
            }
            for child in &node.children {
                stack.push(child);
            }
        }
        // Drop entries for nodes that disappeared (e.g. loop items removed or animation removed)
        self.animation_node_starts
            .retain(|k, _| seen.contains(k.as_str()));
        let if_active = self
            .if_transitions
            .sync_tree(&snapshot.tree, now_ms, &self.client, true);
        let state_active =
            self.state_transitions
                .sync_tree(&snapshot.tree, now_ms, &self.client, true);
        !self.animation_paused && (animated_active || if_active || state_active)
    }

    pub(super) fn reset_node_animation(&mut self, node_id: &str) {
        self.sync_animation_clock_now();
        let now_ms = self.animation_now_ms;
        self.animation_node_starts
            .insert(node_id.to_string(), now_ms);
    }

    pub(super) fn trigger_node_animations(&mut self, target: &str) {
        let mut node_ids = Vec::new();
        if let Some(snapshot) = self.client.snapshot.as_ref() {
            collect_animation_targets(&snapshot.tree, target, &self.client, &mut node_ids);
        }
        for node_id in node_ids {
            self.reset_node_animation(&node_id);
        }
    }

    pub(super) fn effective_motion_props_for_node(
        &self,
        node_id: &str,
    ) -> Option<HashMap<String, ResolvedPropValue>> {
        let editable = self.client.resolve_editable_node_id(node_id);
        if let Some(selected) = self.client.selected_node()
            && (selected.id == node_id || editable_node_id(selected) == editable)
        {
            return Some(self.client.effective_props(selected));
        }
        let tree = &self.client.snapshot.as_ref()?.tree;
        let node = tree
            .find_by_id(&editable)
            .or_else(|| find_render_node_by_source(tree, &editable))?;
        Some(self.client.effective_props(node))
    }

    pub(super) fn current_motion_keyframes_for_node(
        &self,
        node_id: &str,
    ) -> Option<Vec<AnimationKeyframe>> {
        let props = self.effective_motion_props_for_node(node_id)?;
        if let Some(spec) = AnimationSpec::from_resolved_props(&props)
            && spec.is_custom()
        {
            return Some(spec.keyframes);
        }
        let raw = match props.get("keyframes") {
            Some(ResolvedPropValue::String { value }) => Some(value.as_str()),
            _ => None,
        };
        raw.and_then(|s| parse_keyframes(s).ok())
    }

    pub(super) fn update_selected_node_keyframes(
        &mut self,
        keyframes: Vec<AnimationKeyframe>,
        selected: Option<usize>,
    ) {
        let Some(selected_node) = self.client.selected_node() else {
            return;
        };
        let edit_id = editable_node_id(selected_node).to_string();
        let ui_id = selected_node.id.clone();
        let encoded = format_keyframes(&keyframes);
        self.client.set_live_node_override(
            &edit_id,
            "keyframes",
            ResolvedPropValue::String {
                value: encoded.clone(),
            },
        );
        if let Some(patch) = self.client.take_throttled_preview_patch() {
            self.backend.send(patch);
        }
        if let Some(index) = selected {
            self.inspector_ui.set_selected_keyframe(&ui_id, index);
            self.inspector_ui.set_selected_keyframe(&edit_id, index);
        }
        self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
            node_id: edit_id,
            prop: "keyframes".to_string(),
            value: LiteralValue::Str(encoded),
        }]);
    }

    pub(super) fn selected_motion_keyframes(&self) -> Vec<AnimationKeyframe> {
        let Some(selected) = self.client.selected_node() else {
            return default_custom_keyframes();
        };
        let edit_id = editable_node_id(selected);
        self.current_motion_keyframes_for_node(edit_id)
            .unwrap_or_else(default_custom_keyframes)
    }

    pub(super) fn current_motion_curve_for_node(&self, node_id: &str) -> CubicBezier {
        let Some(props) = self.effective_motion_props_for_node(node_id) else {
            return AnimationEasing::EaseOut.to_bezier();
        };
        if let Some(spec) = AnimationSpec::from_resolved_props(&props) {
            return spec.easing_curve();
        }
        match props.get("easing") {
            Some(ResolvedPropValue::String { value }) => {
                CubicBezier::parse(value).unwrap_or_else(|_| AnimationEasing::EaseOut.to_bezier())
            }
            Some(ResolvedPropValue::Keyword { value }) => AnimationEasing::from_keyword(value)
                .map(AnimationEasing::to_bezier)
                .unwrap_or_else(|| AnimationEasing::EaseOut.to_bezier()),
            _ => AnimationEasing::EaseOut.to_bezier(),
        }
    }

    pub(super) fn apply_curve_drag(
        &mut self,
        node_id: &str,
        handle: usize,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
    ) -> CubicBezier {
        let mut curve = self.current_motion_curve_for_node(node_id);
        let (nx, ny) = widgets::curve_graph_value_from_pointer(bounds, position.x, position.y);
        let nx = nx.clamp(0.0, 1.0);
        let ny = ny.clamp(widgets::CURVE_GRAPH_Y_MIN, widgets::CURVE_GRAPH_Y_MAX);
        if handle == 0 {
            curve.x1 = nx;
            curve.y1 = ny;
        } else {
            curve.x2 = nx;
            curve.y2 = ny;
        }
        let curve = CubicBezier::new(curve.x1, curve.y1, curve.x2, curve.y2).unwrap_or(curve);
        self.client.set_live_node_override(
            node_id,
            "easing",
            ResolvedPropValue::String {
                value: curve.encode(),
            },
        );
        if let Some(patch) = self.client.take_throttled_preview_patch() {
            self.backend.send(patch);
        }
        curve
    }
}

pub(super) fn find_render_node_by_source<'a>(
    node: &'a refinel_core::RenderNode,
    source_id: &str,
) -> Option<&'a refinel_core::RenderNode> {
    if node.source_id.as_deref() == Some(source_id) {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_render_node_by_source(child, source_id) {
            return Some(found);
        }
    }
    None
}

pub(super) fn collect_animation_targets(
    node: &refinel_core::RenderNode,
    target: &str,
    client: &StudioClientState,
    out: &mut Vec<String>,
) {
    if node.id == target || node.source_id.as_deref() == Some(target) {
        let props = client.effective_props(node);
        if canvas_view::animation_spec_from_props(&props).is_some() {
            out.push(node.id.clone());
        }
    }
    for child in &node.children {
        collect_animation_targets(child, target, client, out);
    }
}

pub(super) fn inline_text_edit_target_is_valid(
    comparing_variants: bool,
    selected_node_id: Option<&str>,
    node_exists: bool,
    node_id: &str,
) -> bool {
    !comparing_variants && selected_node_id == Some(node_id) && node_exists
}

impl Render for StudioView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_instant)
            .as_secs_f32()
            .min(0.05);
        self.last_frame_instant = now;
        self.motion.begin_frame(dt);

        self.drain_backend_events(window, cx);
        self.sync_selection_transitions(cx);
        self.poll_pending_long_press(now);
        let held = self.resolve_option_held(window);
        self.apply_option_held(held);
        self.sync_ticks_paused();
        self.sync_inline_text_edit_state(cx);
        self.step_ui_test(window, cx);
        let has_live_animations = self.update_animation_clock(cx);

        let (chrome_theme, preview_theme) = self.resolve_themes(window);
        self.last_resolved_is_dark = preview_theme.is_dark;
        if let Some((vw, _)) = self
            .client
            .viewport
            .active_size()
            .or(self.last_sent_viewport)
        {
            self.inspector_ui.preview_viewport_width = vw as f64;
        }
        self.inspector_ui.selected_node_size =
            self.client.selected_node_id.as_deref().and_then(|sel_id| {
                let reg = self.bounds_reg.borrow();
                reg.nodes.get(sel_id).map(|g| {
                    (
                        f32::from(g.bounds.size.width) as f64,
                        f32::from(g.bounds.size.height) as f64,
                    )
                })
            });
        self.sync_text_inputs(&chrome_theme, &preview_theme, window, cx);

        let is_comparing = self.client.is_comparing_variants();
        let is_component_preview = self.client.canvas_is_component_preview();
        if (is_comparing || is_component_preview) && self.viewport_menu_open {
            self.viewport_menu_open = false;
        }
        let active_viewport_size = (!is_comparing && !is_component_preview)
            .then(|| self.client.viewport.active_size())
            .flatten();
        let hover_previewing = !is_comparing && self.client.is_hover_preview_active();
        let inspector_visible =
            !is_comparing && !hover_previewing && self.client.selected_node_id.is_some();
        let popover_visible =
            inspector_visible && self.client.presentation == InspectorPresentation::Popover;
        let chat_docked = self.client.chat_is_docked();
        let inspector_docked = self.client.inspector_is_docked(is_comparing);
        let right_dock_visible = chat_docked || inspector_docked;
        let right_dock_has_tabs = self.client.right_dock_has_tabs(is_comparing);
        let active_right_dock_tab = self.client.active_right_dock_tab(is_comparing);
        let chat_popover_visible = self.client.chat_presentation == InspectorPresentation::Popover;

        let vp = window.viewport_size();
        let total_w = f32::from(vp.width).max(320.0);
        let total_h = f32::from(vp.height).max(240.0);
        let requested_right_w = if right_dock_visible {
            if chat_docked {
                chat_panel::CHAT_PANEL_WIDTH
            } else {
                RefinelPopoverLayout::DEFAULT_WIDTH
            }
        } else {
            0.0
        };
        let left_rail_w = left_rail::LEFT_RAIL_WIDTH;
        let drawer_open = !is_comparing && self.client.left_drawer != LeftDrawerKind::None;
        let drawer_w = left_drawer::drawer_width_for(self.client.left_drawer);
        let can_pin_drawer = (total_w - left_rail_w - requested_right_w)
            >= left_drawer::min_workspace_width_for_dock(self.client.left_drawer);
        // On wide viewports, dock the drawer beside the canvas so hover previews and live edits
        // are never occluded; on narrow viewports, float as an overlay.
        let drawer_docked = drawer_open && can_pin_drawer;
        let left_reserved_w = left_rail_w + if drawer_docked { drawer_w } else { 0.0 };
        let layout = InsetWorkspaceLayout::compute(total_w, left_reserved_w, requested_right_w);
        let right_side_w = layout.right_width;
        let canvas_w = layout.canvas_width;
        let canvas_h = total_h;

        if self.client.snapshot.is_some() && !is_component_preview {
            let effective_vp = match active_viewport_size {
                Some((w, h)) => (w, h),
                None => (
                    canvas_w.round().max(1.0) as u32,
                    canvas_h.round().max(1.0) as u32,
                ),
            };
            if self.last_sent_viewport != Some(effective_vp) {
                self.last_sent_viewport = Some(effective_vp);
                self.client.last_viewport_size =
                    (f64::from(effective_vp.0), f64::from(effective_vp.1));
                self.backend.send(ClientMessage::SetViewport {
                    width: f64::from(effective_vp.0),
                    height: f64::from(effective_vp.1),
                });
            }
        }

        self.sync_preview_node_state();
        let view_handle = cx.entity();

        // Build Canvas or Comparison workspace
        let main_workspace = if is_comparing {
            let vh_adopt = view_handle.clone();
            let vh_act = view_handle.clone();
            let comp_cbs = ComparisonCallbacks {
                on_adopt_variant: Rc::new(move |vid, _w, cx| {
                    vh_adopt.update(cx, |this, cx| {
                        this.backend
                            .send(ClientMessage::AdoptVariant { variant_id: vid });
                        cx.notify();
                    });
                }),
                on_invoke_variant_action: Rc::new(move |vid, action, args, _w, cx| {
                    vh_act.update(cx, |this, _| {
                        this.backend.send(ClientMessage::InvokeVariantAction {
                            variant_id: vid,
                            action,
                            args,
                        });
                    });
                }),
            };
            comparison::render_comparison_workspace(
                &self.client,
                &chrome_theme,
                &preview_theme,
                &self.fonts,
                &self.canvas_text_inputs,
                &comp_cbs,
            )
        } else if let Some(snap) = self.client.canvas_snapshot() {
            let vh_act = view_handle.clone();
            let vh_sel = view_handle.clone();
            let vh_edit = view_handle.clone();
            let vh_rc = view_handle.clone();
            let vh_drag = view_handle.clone();
            let vh_space = view_handle.clone();

            let active_drop = match &self.active_drag {
                Some(ActivePointerDrag::CanvasReorder {
                    engaged: true,
                    drop_preview: Some(dp),
                    ..
                }) => Some(dp),
                _ => None,
            };

            let active_spacing = match &self.active_drag {
                Some(ActivePointerDrag::CanvasSpacing {
                    node_id,
                    kind,
                    current_value,
                    ..
                }) if self.client.selected_node_id.as_deref() == Some(node_id.as_str()) => {
                    Some((*kind, *current_value))
                }
                _ => None,
            };

            let cbs = CanvasCallbacks {
                on_invoke_action: Rc::new(move |action, args, _w, cx| {
                    vh_act.update(cx, |this, cx| {
                        this.finish_inline_text_edit(cx);
                        this.backend
                            .send(ClientMessage::InvokeAction { action, args });
                    });
                }),
                on_invoke_event: {
                    let vh_evt = view_handle.clone();
                    Rc::new(move |event, source_id, _w, cx| {
                        vh_evt.update(cx, |this, _| {
                            this.backend
                                .send(ClientMessage::InvokeEvent { event, source_id });
                        });
                    })
                },
                on_set_state: {
                    let vh_state = view_handle.clone();
                    Rc::new(move |name, value, _w, cx| {
                        vh_state.update(cx, |this, cx| {
                            this.backend.send(ClientMessage::SetState { name, value });
                            cx.notify();
                        });
                    })
                },
                on_start_canvas_slider_drag: {
                    let vh_csl = view_handle.clone();
                    Rc::new(move |start, _w, cx| {
                        vh_csl.update(cx, |this, cx| {
                            this.open_select_id = None;
                            this.open_date_picker = None;
                            this.apply_canvas_slider_value(
                                &start.state_name,
                                start.is_int,
                                start.min,
                                start.max,
                                start.step,
                                start.bounds,
                                start.pointer_x,
                                &start.on_change,
                                start.change_event_source.as_deref(),
                            );
                            this.active_drag = Some(ActivePointerDrag::CanvasSlider {
                                state_name: start.state_name,
                                is_int: start.is_int,
                                min: start.min,
                                max: start.max,
                                step: start.step,
                                bounds: start.bounds,
                                on_change: start.on_change,
                                change_event_source: start.change_event_source,
                            });
                            cx.notify();
                        });
                    })
                },
                on_start_long_press: {
                    let vh_lp = view_handle.clone();
                    Rc::new(move |start, _w, cx| {
                        vh_lp.update(cx, |this, _| {
                            this.start_pending_long_press(start);
                        });
                    })
                },
                on_toggle_select: {
                    let vh_sel_dd = view_handle.clone();
                    Rc::new(move |nid, _w, cx| {
                        vh_sel_dd.update(cx, |this, cx| {
                            this.open_date_picker = None;
                            if this.open_select_id.as_deref() == Some(nid.as_str()) {
                                this.open_select_id = None;
                            } else {
                                this.open_select_id = Some(nid);
                            }
                            cx.notify();
                        });
                    })
                },
                on_toggle_date_picker: {
                    let vh_dp = view_handle.clone();
                    Rc::new(move |nid, year, month, _w, cx| {
                        vh_dp.update(cx, |this, cx| {
                            this.open_select_id = None;
                            if this
                                .open_date_picker
                                .as_ref()
                                .is_some_and(|(id, _, _)| id == &nid)
                            {
                                this.open_date_picker = None;
                            } else {
                                this.open_date_picker = Some((nid, year, month));
                            }
                            cx.notify();
                        });
                    })
                },
                on_navigate_date_picker: {
                    let vh_dp_nav = view_handle.clone();
                    Rc::new(move |year, month, _w, cx| {
                        vh_dp_nav.update(cx, |this, cx| {
                            if let Some((id, _, _)) = &this.open_date_picker {
                                this.open_date_picker = Some((id.clone(), year, month));
                                cx.notify();
                            }
                        });
                    })
                },
                on_toggle_password_visibility: {
                    let vh_pw = view_handle.clone();
                    Rc::new(move |nid, _w, cx| {
                        vh_pw.update(cx, |this, cx| {
                            if !this.revealed_passwords.remove(&nid) {
                                this.revealed_passwords.insert(nid);
                            }
                            cx.notify();
                        });
                    })
                },
                on_select_node: Rc::new(move |nid, window, cx| {
                    vh_sel.update(cx, |this, cx| {
                        this.context_menu = None;
                        this.finish_inline_text_edit(cx);
                        window.focus(&this.focus_handle);
                        this.select_node(Some(nid), None, None);
                        this.sync_option_modifier(window, cx);
                        cx.notify();
                    });
                }),
                on_edit_text_node: Rc::new(move |nid, window, cx| {
                    vh_edit.update(cx, |this, cx| {
                        this.begin_inline_text_edit(nid, window, cx);
                    });
                }),
                on_right_click_node: Rc::new(move |nid, pos, _w, cx| {
                    vh_rc.update(cx, |this, cx| {
                        this.finish_inline_text_edit(cx);
                        this.context_menu = Some(ContextMenuState {
                            node_id: nid,
                            position: pos,
                        });
                        cx.notify();
                    });
                }),
                on_start_node_drag: Rc::new(move |nid, pos, _w, cx| {
                    vh_drag.update(cx, |this, _| {
                        this.active_drag = Some(ActivePointerDrag::CanvasReorder {
                            node_id: nid,
                            start_pos: pos,
                            engaged: false,
                            drop_preview: None,
                        });
                    });
                }),
                on_start_spacing_drag: Rc::new(move |nid, kind, cur_val, pos, _w, cx| {
                    vh_space.update(cx, |this, cx| {
                        this.backend
                            .send(ClientMessage::SetDragLock { active: true });
                        this.active_drag = Some(ActivePointerDrag::CanvasSpacing {
                            node_id: nid,
                            kind,
                            start_value: cur_val,
                            start_pos: pos,
                            current_value: cur_val,
                            changed: false,
                        });
                        cx.notify();
                    });
                }),
            };

            let opts = CanvasRenderOptions {
                scope_id: "main",
                allow_editing: !hover_previewing,
                apply_live_overrides: !hover_previewing,
                root_corner_radius: if active_viewport_size.is_some() {
                    viewport::VIEWPORT_FRAME_RADIUS
                } else {
                    0.0
                },
                hovered_node_id: if hover_previewing {
                    None
                } else {
                    self.hovered_canvas_node.as_deref()
                },
                hovered_spacing_handle: if hover_previewing {
                    None
                } else {
                    self.hovered_spacing_handle
                },
                active_spacing_drag: if hover_previewing {
                    None
                } else {
                    active_spacing
                },
                active_drop_preview: if hover_previewing { None } else { active_drop },
                animation_now_ms: Some(self.animation_now_ms),
                animation_starts: Some(&self.animation_node_starts),
                inline_text_edit: if hover_previewing {
                    None
                } else {
                    self.inline_text_edit
                        .as_ref()
                        .map(|edit| canvas_view::InlineTextEditRender {
                            node_id: edit.node_id.as_str(),
                            input: &edit.input,
                        })
                },
                open_select_id: if hover_previewing {
                    None
                } else {
                    self.open_select_id.as_deref()
                },
                open_date_picker: if hover_previewing {
                    None
                } else {
                    self.open_date_picker
                        .as_ref()
                        .map(|(id, y, m)| (id.as_str(), *y, *m))
                },
                revealed_passwords: Some(&self.revealed_passwords),
                if_transitions: Some(&self.if_transitions),
                state_transitions: Some(&self.state_transitions),
                prepared: None,
                is_component_preview,
                is_ui_test_active: self.is_ui_test_active(),
            };

            let canvas_tree = canvas_view::render_canvas_tree(
                &snap.tree,
                &self.client,
                &preview_theme,
                &chrome_theme,
                &self.fonts,
                &self.canvas_text_inputs,
                Rc::clone(&self.bounds_reg),
                &opts,
                &cbs,
            );
            if let Some((vp_w, vp_h)) = active_viewport_size {
                let stage_layout = ViewportStageLayout::compute(canvas_w, vp_w);
                let active_resize_axis = match &self.active_drag {
                    Some(ActivePointerDrag::ViewportResize { axis, .. }) => Some(*axis),
                    _ => None,
                };
                let vh_resize = view_handle.clone();
                let stage_cbs = ViewportStageCallbacks {
                    on_start_resize: Rc::new(move |axis, pos, centered_x, window, cx| {
                        vh_resize.update(cx, |this, cx| {
                            window.focus(&this.focus_handle);
                            this.viewport_menu_open = false;
                            let (cur_w, cur_h) = this
                                .client
                                .viewport
                                .active_size()
                                .unwrap_or(this.viewport_last_responsive_size);
                            this.active_drag = Some(ActivePointerDrag::ViewportResize {
                                axis,
                                start_pos: pos,
                                start_w: cur_w,
                                start_h: cur_h,
                                centered_x,
                            });
                            cx.notify();
                        });
                    }),
                };
                viewport::render_viewport_stage(
                    canvas_tree,
                    vp_w,
                    vp_h,
                    stage_layout,
                    active_resize_axis,
                    &chrome_theme,
                    &preview_theme,
                    &self.viewport_stage_scroll,
                    &stage_cbs,
                )
            } else {
                canvas_tree
            }
        } else {
            div()
                .w_full()
                .h_full()
                .bg(chrome_theme.canvas_bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(lucide_icon(Icon::Wifi, 28.0, chrome_theme.text_secondary))
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(chrome_theme.text_secondary)
                        .child(self.client.connection_state.label()),
                )
                .into_any_element()
        };

        // Left tool rail callbacks (Screens, Components, Styles, Theme, Assets)
        let left_rail_cbs = LeftRailCallbacks {
            on_toggle_drawer: {
                let vh = view_handle.clone();
                Rc::new(move |kind, window, cx| {
                    vh.update(cx, |this, cx| {
                        let next = if this.client.left_drawer == kind {
                            LeftDrawerKind::None
                        } else {
                            kind
                        };
                        this.set_left_drawer(next, Some(window), cx);
                    });
                })
            },
        };
        let left_rail_el =
            left_rail::render_left_tool_rail(&self.client, &chrome_theme, &left_rail_cbs);

        // Floating HUD callbacks
        let hud_cbs = HudCallbacks {
            on_set_edit_mode: {
                let vh = view_handle.clone();
                Rc::new(move |enabled, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.finish_inline_text_edit(cx);
                        window.focus(&this.focus_handle);
                        this.client.is_pinned_edit_mode = enabled;
                        if enabled {
                            this.pending_long_press = None;
                        }
                        this.clear_left_drawer_hover();
                        this.sync_option_modifier(window, cx);
                        if !this.client.is_edit_mode() {
                            this.hovered_canvas_node = None;
                            this.hovered_spacing_handle = None;
                        }
                        cx.notify();
                    });
                })
            },
            on_dismiss_comparison: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.send(ClientMessage::DismissVariants);
                        cx.notify();
                    });
                })
            },
            on_undo: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.cancel_pending_debounced_commits();
                        this.inspector_ui.armed_state_overrides.clear();
                        this.inspector_ui.state_prop_menu_open = false;
                        this.backend.send(ClientMessage::Undo);
                        cx.notify();
                    });
                })
            },
            on_redo: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.cancel_pending_debounced_commits();
                        this.inspector_ui.armed_state_overrides.clear();
                        this.inspector_ui.state_prop_menu_open = false;
                        this.backend.send(ClientMessage::Redo);
                        cx.notify();
                    });
                })
            },
            on_cycle_theme: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.color_scheme_pref = this.client.color_scheme_pref.next();
                        this.schedule_studio_settings_save(50);
                        cx.notify();
                    });
                })
            },
            on_toggle_viewport_menu: {
                let vh = view_handle.clone();
                Rc::new(move |window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        if !this.client.is_comparing_variants()
                            && !this.client.canvas_is_component_preview()
                        {
                            this.viewport_menu_open = !this.viewport_menu_open;
                            if this.viewport_menu_open {
                                this.context_menu = None;
                                this.viewport_menu_scroll
                                    .set_offset(point(px(0.0), px(0.0)));
                            }
                        }
                        cx.notify();
                    });
                })
            },
            on_toggle_mock: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.mock_mode = !this.client.mock_mode;
                        this.backend.send(ClientMessage::SetMockMode {
                            enabled: this.client.mock_mode,
                        });
                        this.schedule_studio_settings_save(50);
                        cx.notify();
                    });
                })
            },
        };

        let hud_el = hud::render_floating_hud(
            &self.client,
            &chrome_theme,
            &mut self.motion,
            canvas_w,
            self.viewport_menu_open,
            &hud_cbs,
        );

        let back_pill_el = hud::render_back_button_pill(&self.client, &chrome_theme, {
            let vh = view_handle.clone();
            Rc::new(move |window, cx| {
                vh.update(cx, |this, cx| {
                    this.finish_inline_text_edit(cx);
                    window.focus(&this.focus_handle);
                    this.hovered_canvas_node = None;
                    this.hovered_spacing_handle = None;
                    this.backend.send(ClientMessage::NavigateBack);
                    cx.notify();
                });
            })
        });
        let hover_preview_badge_el = if hover_previewing {
            self.client
                .hover_preview_target
                .as_ref()
                .map(|target| hud::render_hover_preview_badge(target, &chrome_theme))
        } else {
            None
        };

        // Inspector callbacks (shared between Floating Popover and Outward Side Panel)
        let insp_cbs = InspectorCallbacks {
            on_toggle_presentation: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.presentation = this.client.presentation.toggle();
                        this.popover_offset = (0.0, 0.0);
                        this.studio_state.popover_offset = (0.0, 0.0);
                        if this.client.presentation == InspectorPresentation::SidePanel {
                            this.client.right_dock_tab = RightDockTab::Edit;
                            this.client.edit_panel_open = true;
                        }
                        this.schedule_studio_settings_save(50);
                        this.schedule_studio_state_save(200);
                        cx.notify();
                    });
                })
            },
            on_start_popover_drag: {
                let vh = view_handle.clone();
                Rc::new(move |pos, _w, cx| {
                    vh.update(cx, |this, _| {
                        this.active_drag = Some(ActivePointerDrag::Popover {
                            start_pos: pos,
                            start_offset: this.popover_offset,
                        });
                    });
                })
            },
            on_edit_style: {
                let vh = view_handle.clone();
                Rc::new(move |style_name, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.selected_style = Some(style_name);
                        this.inspector_ui.style_menu_open_key = None;
                        this.style_search_draft.clear();
                        this.style_search_query.clear();
                        this.style_search_input
                            .update(cx, |inp, cx| inp.set_text("", cx));
                        this.close_trigger_target_menu(cx);
                        this.set_left_drawer(LeftDrawerKind::Styles, Some(window), cx);
                    });
                })
            },
            on_select_style: {
                let vh = view_handle.clone();
                Rc::new(move |style_name, _window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.selected_style = Some(style_name);
                        cx.notify();
                    });
                })
            },
            on_select_theme_color_mode: {
                let vh = view_handle.clone();
                Rc::new(move |is_dark, _window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.theme_color_is_dark = Some(is_dark);
                        cx.notify();
                    });
                })
            },
            on_toggle_theme_token_menu: {
                let vh = view_handle.clone();
                Rc::new(move |category, window, cx| {
                    vh.update(cx, |this, cx| {
                        let input_key = format!("tok_name:{}", category.as_str());
                        if let Some(pending) = this.client.flush_debounced_commit(&input_key) {
                            this.send_commit_ops(pending);
                        }
                        window.focus(&this.focus_handle);
                        this.inspector_ui.toggle_theme_token_menu(category);
                        cx.notify();
                    });
                })
            },
            on_select_theme_token: {
                let vh = view_handle.clone();
                Rc::new(move |category, name, window, cx| {
                    vh.update(cx, |this, cx| {
                        let input_key = format!("tok_name:{}", category.as_str());
                        if let Some(pending) = this.client.flush_debounced_commit(&input_key) {
                            this.send_commit_ops(pending);
                        }
                        this.inspector_ui
                            .set_selected_theme_token(category, Some(name.clone()));
                        this.inspector_ui.theme_token_menu_open = None;
                        this.sync_theme_token_name_input(category, Some(&name), cx);
                        window.focus(&this.focus_handle);
                        cx.notify();
                    });
                })
            },
            on_add_theme_token: {
                let vh = view_handle.clone();
                Rc::new(move |category, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.add_theme_token(category, window, cx);
                    });
                })
            },
            on_delete_theme_token: {
                let vh = view_handle.clone();
                Rc::new(move |category, name, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.delete_theme_token(category, name, window, cx);
                    });
                })
            },
            on_toggle_weight_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, _window, cx| {
                    vh.update(cx, |this, cx| {
                        if this.inspector_ui.weight_menu_open_key.as_deref() == Some(key.as_str()) {
                            this.inspector_ui.weight_menu_open_key = None;
                        } else {
                            this.inspector_ui.weight_menu_open_key = Some(key);
                        }
                        cx.notify();
                    });
                })
            },
            on_set_weight_custom: {
                let vh = view_handle.clone();
                Rc::new(move |key, custom, _window, cx| {
                    vh.update(cx, |this, cx| {
                        if custom {
                            this.inspector_ui.weight_custom_keys.insert(key);
                        } else {
                            this.inspector_ui.weight_custom_keys.remove(&key);
                        }
                        cx.notify();
                    });
                })
            },
            on_select_category: {
                let vh = view_handle.clone();
                Rc::new(move |cat, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.inspector_ui.set_category(cat);
                        this.style_search_draft.clear();
                        this.style_search_query.clear();
                        this.style_search_input
                            .update(cx, |inp, cx| inp.set_text("", cx));
                        this.close_trigger_target_menu(cx);
                        this.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    });
                })
            },
            on_select_node_state: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, state_name, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        let edit_id = this.client.resolve_editable_node_id(&node_id);
                        let resp_cond = state_name.as_deref().and_then(|sname| {
                            this.inspector_ui
                                .pending_responsive_state
                                .as_ref()
                                .filter(|p| p.matches(&edit_id, sname))
                                .map(|p| p.condition)
                                .or_else(|| {
                                    this.client
                                        .selected_node()
                                        .filter(|n| editable_node_id(n) == edit_id)
                                        .and_then(|n| n.states.iter().find(|s| s.name == sname))
                                        .and_then(|s| ViewportCondition::parse(&s.condition_source))
                                })
                        });
                        this.inspector_ui.set_node_state(&edit_id, state_name);
                        if let Some(cond) = resp_cond {
                            this.sync_viewport_to_responsive_condition(cond);
                        }
                        this.close_trigger_target_menu(cx);
                        this.sync_preview_node_state();
                        cx.notify();
                    });
                })
            },
            on_arm_responsive_state: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, state_name, cond, upsert_sent, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        let edit_id = this.client.resolve_editable_node_id(&node_id);
                        this.inspector_ui.pending_responsive_state = Some(PendingResponsiveState {
                            node_id: edit_id.clone(),
                            state_name: state_name.clone(),
                            condition: cond,
                            upsert_sent,
                        });
                        this.inspector_ui.set_node_state(&edit_id, Some(state_name));
                        this.sync_viewport_to_responsive_condition(cond);
                        this.close_trigger_target_menu(cx);
                        this.sync_preview_node_state();
                        cx.notify();
                    });
                })
            },
            on_toggle_responsive_state_menu: {
                let vh = view_handle.clone();
                Rc::new(move |_window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.add_responsive_state_menu_open =
                            !this.inspector_ui.add_responsive_state_menu_open;
                        this.inspector_ui.state_menu_open = false;
                        cx.notify();
                    });
                })
            },
            on_add_interaction_state: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, kind, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        let edit_id = this.client.resolve_editable_node_id(&node_id);
                        let state_name = match kind {
                            refinel_core::InteractionQueryKind::Hovered => "hovered",
                            refinel_core::InteractionQueryKind::Pressed => "pressed",
                            refinel_core::InteractionQueryKind::Focused => "focused",
                        }
                        .to_string();
                        this.inspector_ui.add_responsive_state_menu_open = false;
                        this.inspector_ui
                            .set_node_state(&edit_id, Some(state_name.clone()));
                        this.send_commit_ops(vec![RewriteOp::UpsertNodeState {
                            node_id: edit_id,
                            state: refinel_core::NodeStateSpec {
                                name: state_name,
                                when: refinel_core::document::ExprSpec::InteractionQuery {
                                    kind,
                                    target: None,
                                },
                                props: std::collections::BTreeMap::new(),
                            },
                        }]);
                        this.sync_preview_node_state();
                        cx.notify();
                    });
                })
            },
            on_remove_node_state: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, state_name, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        let edit_id = this.client.resolve_editable_node_id(&node_id);
                        this.inspector_ui.set_node_state(&edit_id, None);
                        this.send_commit_ops(vec![RewriteOp::RemoveNodeState {
                            node_id: edit_id,
                            state_name,
                        }]);
                        this.sync_preview_node_state();
                        cx.notify();
                    });
                })
            },
            on_select_gradient_stop: {
                let vh = view_handle.clone();
                Rc::new(move |grad_key, idx, _window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui
                            .selected_gradient_stop
                            .insert(grad_key, idx);
                        cx.notify();
                    });
                })
            },
            on_cache_gradient: {
                let vh = view_handle.clone();
                Rc::new(move |grad_key, angle, stops, _window, cx| {
                    vh.update(cx, |this, _cx| {
                        this.inspector_ui
                            .last_gradients
                            .insert(grad_key, (angle, stops));
                    });
                })
            },
            on_set_individual_mode: {
                let vh = view_handle.clone();
                Rc::new(move |node_key, is_border, individual, _window, cx| {
                    vh.update(cx, |this, cx| {
                        if is_border {
                            this.inspector_ui
                                .individual_border_nodes
                                .insert(node_key, individual);
                        } else {
                            this.inspector_ui
                                .individual_radius_nodes
                                .insert(node_key, individual);
                        }
                        cx.notify();
                    });
                })
            },
            on_set_focused_edge_prop: {
                let vh = view_handle.clone();
                Rc::new(move |prop_name, _window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.focused_edge_prop = Some(prop_name);
                        cx.notify();
                    });
                })
            },
            on_toggle_prop_state_override: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, state_name, prop, enabled, window, cx| {
                    vh.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.toggle_prop_state_override(&node_id, &state_name, &prop, enabled);
                        cx.notify();
                    });
                })
            },
            on_toggle_state_prop_menu: {
                let vh = view_handle.clone();
                Rc::new(move |_window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.state_prop_menu_open =
                            !this.inspector_ui.state_prop_menu_open;
                        cx.notify();
                    });
                })
            },
            on_toggle_state_menu: {
                let vh = view_handle.clone();
                Rc::new(move |_window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.state_menu_open = !this.inspector_ui.state_menu_open;
                        this.inspector_ui
                            .state_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    });
                })
            },
            on_toggle_font_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, _w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.inspector_ui.font_menu_open_key.as_deref() == Some(key.as_str()) {
                            this.inspector_ui.font_menu_open_key = None;
                        } else {
                            this.inspector_ui.font_menu_open_key = Some(key);
                        }
                        this.inspector_ui
                            .font_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                        cx.notify();
                    });
                })
            },
            on_open_font_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, _w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.inspector_ui.font_menu_open_key.as_deref() != Some(key.as_str()) {
                            this.inspector_ui.font_menu_open_key = Some(key);
                            this.inspector_ui
                                .font_drawer_scroll
                                .set_offset(point(px(0.0), px(0.0)));
                            cx.notify();
                        }
                    });
                })
            },
            on_toggle_icon_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_icon_menu(&key);
                        if this.inspector_ui.icon_menu_open_key.as_deref() == Some(key.as_str()) {
                            let handle = this.icon_search_input.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        } else {
                            this.icon_search_draft.clear();
                            this.icon_search_query.clear();
                            this.icon_search_input
                                .update(cx, |inp, cx| inp.set_text("", cx));
                        }
                        cx.notify();
                    });
                })
            },
            on_toggle_style_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_style_menu(&key);
                        if this.inspector_ui.style_menu_open_key.as_deref() == Some(key.as_str()) {
                            let handle = this.style_search_input.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        } else {
                            this.style_search_draft.clear();
                            this.style_search_query.clear();
                            this.style_search_input
                                .update(cx, |inp, cx| inp.set_text("", cx));
                        }
                        cx.notify();
                    });
                })
            },
            on_toggle_trigger_target_menu: {
                let vh = view_handle.clone();
                Rc::new(move |key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_trigger_target_menu(&key);
                        if this.inspector_ui.trigger_target_menu_open_key.as_deref()
                            == Some(key.as_str())
                        {
                            let handle = this.trigger_target_search_input.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        } else {
                            this.clear_trigger_target_search(cx);
                        }
                        cx.notify();
                    });
                })
            },
            on_pick_icon: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, prop, icon_name, key, window, cx| {
                    vh.update(cx, |this, cx| {
                        this.client.set_live_node_override(
                            &node_id,
                            &prop,
                            ResolvedPropValue::Icon {
                                name: icon_name.clone(),
                                shapes: refinel_core::resolve_icon_shapes(&icon_name),
                            },
                        );
                        if let Some(patch) = this.client.take_throttled_preview_patch() {
                            this.backend.send(patch);
                        }
                        this.send_commit_ops(vec![RewriteOp::SetNodePropIcon {
                            node_id,
                            prop,
                            icon_ref: format!(":icon/{icon_name}"),
                        }]);
                        this.inspector_ui.icon_menu_open_key = None;
                        this.inspector_ui
                            .icon_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                        this.icon_search_draft.clear();
                        this.icon_search_query.clear();
                        this.icon_search_input
                            .update(cx, |inp, cx| inp.set_text("", cx));
                        let _ = key;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    });
                })
            },
            on_pick_custom_font: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, prop, font_name, key, window, cx| {
                    vh.update(cx, |this, cx| {
                        let input_key = format!("font_custom:{key}");
                        this.client.cancel_debounced_commit(&input_key);
                        this.client.set_live_node_override(
                            &node_id,
                            &prop,
                            ResolvedPropValue::String {
                                value: font_name.clone(),
                            },
                        );
                        this.inspector_drafts
                            .insert(input_key.clone(), font_name.clone());
                        if let Some(entity) = this.inspector_inputs.get(&input_key).cloned() {
                            entity.update(cx, |inp, cx| inp.set_text(font_name.clone(), cx));
                        }
                        this.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id,
                            prop,
                            value: LiteralValue::Str(font_name),
                        }]);
                        this.inspector_ui.font_menu_open_key = None;
                        this.inspector_ui
                            .font_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                        window.focus(&this.focus_handle);
                        cx.notify();
                    });
                })
            },
            on_toggle_color_picker: {
                let vh = view_handle.clone();
                Rc::new(move |pk, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.toggle_color_picker(&pk);
                        cx.notify();
                    });
                })
            },
            on_commit_ops: {
                let vh = view_handle.clone();
                Rc::new(move |ops, window, cx| {
                    vh.update(cx, |this, cx| {
                        let touches_font = ops.iter().any(|op| {
                            matches!(
                                op,
                                RewriteOp::SetNodePropLiteral { prop, .. }
                                    | RewriteOp::RemoveNodeProp { prop, .. }
                                    if prop == "font"
                            )
                        });
                        if touches_font {
                            this.inspector_ui.font_menu_open_key = None;
                            this.inspector_ui
                                .font_drawer_scroll
                                .set_offset(point(px(0.0), px(0.0)));
                            window.focus(&this.focus_handle);
                        }
                        this.send_commit_ops(ops);
                        cx.notify();
                    });
                })
            },
            on_start_slider_drag: {
                let vh = view_handle.clone();
                Rc::new(move |target, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend
                            .send(ClientMessage::SetDragLock { active: true });
                        if let SliderTarget::MotionKeyframe { node_id, .. } = &target {
                            this.reset_node_animation(node_id);
                        }
                        let val = this.apply_slider_drag(&target, bounds, ev.position.x);
                        this.active_drag = Some(ActivePointerDrag::Slider {
                            target,
                            bounds,
                            last_value: val,
                        });
                        cx.notify();
                    });
                })
            },
            on_start_hsv_sv_drag: {
                let vh = view_handle.clone();
                Rc::new(move |target, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend
                            .send(ClientMessage::SetDragLock { active: true });
                        let pk = match &target {
                            ColorTarget::LiteralNodeProp { picker_key, .. }
                            | ColorTarget::TokenColor { picker_key, .. }
                            | ColorTarget::GradientStop { picker_key, .. } => picker_key.as_str(),
                        };
                        let (h, _, _) = *this
                            .inspector_ui
                            .hsv_cache
                            .get(pk)
                            .unwrap_or(&(0.6, 0.7, 0.9));
                        let s = ((f32::from(ev.position.x) - f32::from(bounds.origin.x))
                            / f32::from(bounds.size.width).max(1.0))
                        .clamp(0.0, 1.0);
                        let v = (1.0
                            - (f32::from(ev.position.y) - f32::from(bounds.origin.y))
                                / f32::from(bounds.size.height).max(1.0))
                        .clamp(0.0, 1.0);
                        let hex = this.apply_hsv_update(&target, (h, s, v));
                        this.active_drag = Some(ActivePointerDrag::HsvSv {
                            target,
                            bounds,
                            last_hex: hex,
                        });
                        cx.notify();
                    });
                })
            },
            on_start_hsv_hue_drag: {
                let vh = view_handle.clone();
                Rc::new(move |target, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend
                            .send(ClientMessage::SetDragLock { active: true });
                        let pk = match &target {
                            ColorTarget::LiteralNodeProp { picker_key, .. }
                            | ColorTarget::TokenColor { picker_key, .. }
                            | ColorTarget::GradientStop { picker_key, .. } => picker_key.as_str(),
                        };
                        let (_, s, v) = *this
                            .inspector_ui
                            .hsv_cache
                            .get(pk)
                            .unwrap_or(&(0.6, 0.7, 0.9));
                        let h = ((f32::from(ev.position.x) - f32::from(bounds.origin.x))
                            / f32::from(bounds.size.width).max(1.0))
                        .clamp(0.0, 0.9999);
                        let hex = this.apply_hsv_update(&target, (h, s, v));
                        this.active_drag = Some(ActivePointerDrag::HsvHue {
                            target,
                            bounds,
                            last_hex: hex,
                        });
                        cx.notify();
                    });
                })
            },
            on_start_curve_drag: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, handle, bounds, ev, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend
                            .send(ClientMessage::SetDragLock { active: true });
                        this.reset_node_animation(&node_id);
                        let curve = this.apply_curve_drag(&node_id, handle, bounds, ev.position);
                        this.active_drag = Some(ActivePointerDrag::MotionCurve {
                            node_id,
                            bounds,
                            handle,
                            last_curve: curve,
                        });
                        cx.notify();
                    });
                })
            },
            on_replay_animation: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.replay_node_animation(&node_id);
                        cx.notify();
                    });
                })
            },
            on_toggle_animation_pause: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.animation_paused {
                            this.resume_animation();
                        } else {
                            this.pause_animation();
                        }
                        cx.notify();
                    });
                })
            },
            on_motion_select_keyframe: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, index, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.inspector_ui.set_selected_keyframe(&node_id, index);
                        if let Some(sel) = this.client.selected_node() {
                            this.inspector_ui.set_selected_keyframe(&sel.id, index);
                        }
                        cx.notify();
                    });
                })
            },
            on_motion_update_keyframes: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, keyframes, selected, _w, cx| {
                    vh.update(cx, |this, cx| {
                        let encoded = format_keyframes(&keyframes);
                        this.client.set_live_node_override(
                            &node_id,
                            "keyframes",
                            ResolvedPropValue::String {
                                value: encoded.clone(),
                            },
                        );
                        if let Some(patch) = this.client.take_throttled_preview_patch() {
                            this.backend.send(patch);
                        }
                        if let Some(index) = selected {
                            this.inspector_ui.set_selected_keyframe(&node_id, index);
                            if let Some(sel) = this.client.selected_node() {
                                this.inspector_ui.set_selected_keyframe(&sel.id, index);
                            }
                        }
                        this.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id,
                            prop: "keyframes".to_string(),
                            value: LiteralValue::Str(encoded),
                        }]);
                        cx.notify();
                    });
                })
            },
            on_send_node_ai: {
                let vh = view_handle.clone();
                Rc::new(move |node_id, prompt, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.submit_node_ai_prompt(node_id, prompt, cx);
                    });
                })
            },
            on_cancel_node_ai: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.cancel_node_ai();
                        cx.notify();
                    });
                })
            },
            on_clear_node_ai: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        this.backend.clear_node_ai();
                        if !this.client.node_ai.busy {
                            this.client.node_ai = NodeAiSnapshot::default();
                        }
                        cx.notify();
                    });
                })
            },
            on_open_ai_settings: {
                let vh = view_handle.clone();
                Rc::new(move |_w, cx| {
                    vh.update(cx, |this, cx| {
                        if this.client.chat_presentation == InspectorPresentation::SidePanel {
                            this.open_chat_docked();
                        }
                        this.client.ai_settings_open = true;
                        this.client.right_dock_tab = RightDockTab::Chat;
                        this.ai_config_draft = this.client.ai_config.clone();
                        this.pending_secret_update = SecretUpdate::Unchanged;
                        this.clear_api_key_draft_input(cx);
                        this.push_ai_draft_to_inputs(cx);
                        this.schedule_studio_settings_save(50);
                        this.request_fetch_ai_models(false, cx);
                        cx.notify();
                    });
                })
            },
            on_open_component_tab: {
                let vh = view_handle.clone();
                Rc::new(move |comp_name, _w, cx| {
                    vh.update(cx, |this, cx| {
                        this.open_workspace_tab(
                            refinel_server::EditTarget::Component { name: comp_name },
                            cx,
                        );
                    });
                })
            },
            on_set_component_param: {
                let vh = view_handle.clone();
                Rc::new(move |param_name, value, _w, cx| {
                    vh.update(cx, |this, cx| {
                        if let Some(msg) = this.client.set_active_component_param(param_name, value)
                        {
                            this.backend.send(msg);
                        }
                        cx.notify();
                    });
                })
            },
        };

        let insp_inputs = InspectorInputs {
            entities: &self.inspector_inputs,
            drafts: &self.inspector_drafts,
            node_ai_input: &self.node_ai_input,
            node_ai_draft: &self.node_ai_draft,
            icon_search_input: &self.icon_search_input,
            icon_search_query: &self.icon_search_query,
            style_search_input: &self.style_search_input,
            style_search_query: &self.style_search_query,
            trigger_target_search_input: &self.trigger_target_search_input,
            trigger_target_search_query: &self.trigger_target_search_query,
        };

        let left_drawer_el = if drawer_open {
            if self.client.left_drawer.is_editor() {
                let vh_close = view_handle.clone();
                Some(left_drawer::render_left_editor_drawer(
                    self.client.left_drawer,
                    &self.client,
                    &mut self.inspector_ui,
                    &chrome_theme,
                    preview_theme.is_dark,
                    &self.fonts,
                    &mut self.motion,
                    drawer_docked,
                    &self.left_drawer_scroll,
                    &insp_inputs,
                    &insp_cbs,
                    Rc::new(move |window, cx| {
                        vh_close.update(cx, |this, cx| {
                            this.set_left_drawer(LeftDrawerKind::None, Some(window), cx);
                        });
                    }),
                ))
            } else {
                let drawer_cbs = LeftDrawerCallbacks {
                    on_hover_row: {
                        let vh = view_handle.clone();
                        Rc::new(move |row, _w, cx| {
                            vh.update(cx, |this, cx| {
                                this.schedule_hover_left_drawer_row(row, cx);
                            });
                        })
                    },
                    on_leave_drawer: {
                        let vh = view_handle.clone();
                        Rc::new(move |_w, cx| {
                            vh.update(cx, |this, cx| {
                                this.clear_left_drawer_hover();
                                cx.notify();
                            });
                        })
                    },
                    on_confirm_row: {
                        let vh = view_handle.clone();
                        Rc::new(move |row, window, cx| {
                            vh.update(cx, |this, cx| {
                                this.confirm_left_drawer_row(row, Some(window), cx);
                            });
                        })
                    },
                    on_toggle_pin: {
                        let vh = view_handle.clone();
                        Rc::new(move |_w, cx| {
                            vh.update(cx, |this, cx| {
                                this.client.left_drawer_pinned = !this.client.left_drawer_pinned;
                                this.schedule_studio_settings_save(50);
                                cx.notify();
                            });
                        })
                    },
                    on_close: {
                        let vh = view_handle.clone();
                        Rc::new(move |window, cx| {
                            vh.update(cx, |this, cx| {
                                this.set_left_drawer(LeftDrawerKind::None, Some(window), cx);
                            });
                        })
                    },
                    on_clear_search: {
                        let vh = view_handle.clone();
                        Rc::new(move |_w, cx| {
                            vh.update(cx, |this, cx| {
                                this.clear_left_drawer_search(cx);
                            });
                        })
                    },
                    on_toggle_new_component: {
                        let vh = view_handle.clone();
                        Rc::new(move |window, cx| {
                            vh.update(cx, |this, cx| {
                                this.left_drawer_new_component_open =
                                    !this.left_drawer_new_component_open;
                                if this.left_drawer_new_component_open {
                                    let handle = this.new_component_input.read(cx).focus_handle(cx);
                                    window.focus(&handle);
                                }
                                cx.notify();
                            });
                        })
                    },
                    on_submit_new_component: {
                        let vh = view_handle.clone();
                        Rc::new(move |_w, cx| {
                            vh.update(cx, |this, cx| {
                                let name = this.new_component_draft.clone();
                                this.create_new_component_tab(name, cx);
                            });
                        })
                    },
                    on_key_nav: {
                        let vh = view_handle.clone();
                        Rc::new(move |delta, _w, cx| {
                            vh.update(cx, |this, cx| {
                                this.step_left_drawer_selection(delta, cx);
                            });
                        })
                    },
                };
                Some(left_drawer::render_left_drawer(
                    self.client.left_drawer,
                    &self.client,
                    &chrome_theme,
                    drawer_docked,
                    can_pin_drawer,
                    self.hovered_drawer_row.as_ref(),
                    self.last_confirmed_drawer_row.as_ref(),
                    &self.left_drawer_search_input,
                    &self.left_drawer_search_query,
                    self.left_drawer_new_component_open,
                    &self.new_component_input,
                    &self.new_component_draft,
                    &self.left_drawer_scroll,
                    &drawer_cbs,
                ))
            }
        } else {
            None
        };

        // Build Canvas Column (inset inside fixed window size alongside left rail + any docked side panels)
        let show_tab_bar = self.client.open_tabs.len() >= 2;
        let mut canvas_viewport = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(main_workspace)
            // Floating HUD pinned cleanly at top-right of canvas
            .child(div().absolute().top(px(12.0)).right(px(12.0)).child(hud_el));

        let has_top_left_pill = hover_preview_badge_el.is_some() || back_pill_el.is_some();
        if let Some(badge_el) = hover_preview_badge_el {
            let badge_left = if drawer_open && !drawer_docked {
                drawer_w + 20.0
            } else {
                12.0
            };
            canvas_viewport = canvas_viewport.child(
                div()
                    .absolute()
                    .top(px(12.0))
                    .left(px(badge_left))
                    .child(badge_el),
            );
        } else if let Some(back_el) = back_pill_el {
            let back_left = if drawer_open && !drawer_docked {
                drawer_w + 20.0
            } else {
                12.0
            };
            canvas_viewport = canvas_viewport.child(
                div()
                    .absolute()
                    .top(px(12.0))
                    .left(px(back_left))
                    .child(back_el),
            );
        }

        // Floating Responsive Viewport Control Bar (shown only while a device/custom size is active)
        if let Some((vp_w, _)) = active_viewport_size {
            let stage_layout = ViewportStageLayout::compute(canvas_w, vp_w);
            let vh_menu = view_handle.clone();
            let vh_rot = view_handle.clone();
            let vh_reset = view_handle.clone();
            let tb_cbs = ViewportToolbarCallbacks {
                on_toggle_menu: Rc::new(move |window, cx| {
                    vh_menu.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.viewport_menu_open = !this.viewport_menu_open;
                        if this.viewport_menu_open {
                            this.context_menu = None;
                            this.viewport_menu_scroll
                                .set_offset(point(px(0.0), px(0.0)));
                        }
                        cx.notify();
                    });
                }),
                on_rotate: Rc::new(move |window, cx| {
                    vh_rot.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        let next = this.client.viewport.rotated();
                        this.set_viewport_config(next, cx);
                        cx.notify();
                    });
                }),
                on_reset_full: Rc::new(move |window, cx| {
                    vh_reset.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.viewport_menu_open = false;
                        this.set_viewport_config(ViewportConfig::Full, cx);
                        cx.notify();
                    });
                }),
            };
            let toolbar_el = viewport::render_viewport_toolbar(
                &self.client.viewport,
                stage_layout,
                self.viewport_menu_open,
                &self.viewport_width_input,
                &self.viewport_height_input,
                &chrome_theme,
                &tb_cbs,
            );
            let tb_left = if drawer_open && !drawer_docked {
                left_drawer::LEFT_DRAWER_WIDTH + 20.0
            } else {
                12.0
            };
            let tb_top = if stage_layout.toolbar_on_second_row || has_top_left_pill {
                54.0
            } else {
                12.0
            };
            canvas_viewport = canvas_viewport.child(
                div()
                    .absolute()
                    .top(px(tb_top))
                    .left(px(tb_left))
                    .child(toolbar_el),
            );
        }

        let mut docked_drawer_el = None;
        if let Some(drawer_el) = left_drawer_el {
            if drawer_docked {
                docked_drawer_el = Some(drawer_el);
            } else {
                canvas_viewport = canvas_viewport.child(
                    div()
                        .absolute()
                        .top(px(10.0))
                        .bottom(px(10.0))
                        .left(px(10.0))
                        .child(drawer_el),
                );
            }
        }

        let ws_origin_track = Rc::clone(&self.workspace_origin);
        let mut canvas_col = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(chrome_theme.canvas_bg)
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.viewport_menu_open = false;
                    this.clear_left_drawer_hover();
                    let should_close_drawer = match this.client.left_drawer {
                        LeftDrawerKind::None => false,
                        kind if kind.is_navigation() => !this.client.left_drawer_pinned,
                        _ => !drawer_docked,
                    };
                    if should_close_drawer {
                        this.set_left_drawer(LeftDrawerKind::None, Some(window), cx);
                    }
                    this.inspector_ui.font_menu_open_key = None;
                    this.inspector_ui.style_menu_open_key = None;
                    this.inspector_ui.theme_token_menu_open = None;
                    this.style_search_draft.clear();
                    this.style_search_query.clear();
                    this.style_search_input
                        .update(cx, |inp, cx| inp.set_text("", cx));
                    this.close_trigger_target_menu(cx);
                    this.finish_inline_text_edit(cx);
                    window.focus(&this.focus_handle);
                    cx.notify();
                }),
            )
            .child(
                gpui::canvas(
                    move |bounds, _, _| {
                        *ws_origin_track.borrow_mut() =
                            (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .when(show_tab_bar, |el| {
                el.child(self.render_workspace_tab_bar(&chrome_theme, cx))
            })
            .child(canvas_viewport);

        // Floating Inspector Popover (default non-shrinking presentation)
        if popover_visible {
            let (ws_ox, ws_oy) = *self.workspace_origin.borrow();
            let anchor_rect = self.client.selected_node_id.as_deref().and_then(|id| {
                let reg = self.bounds_reg.borrow();
                let g = reg.nodes.get(id)?;
                Some(LayoutRect::from_gpui_bounds(g.bounds, ws_ox, ws_oy))
            });
            let (pop_w, pop_h) = RefinelPopoverLayout::popover_size(
                canvas_w,
                canvas_h,
                RefinelPopoverLayout::DEFAULT_WIDTH,
                RefinelPopoverLayout::DEFAULT_MAX_HEIGHT,
                RefinelPopoverLayout::DEFAULT_MARGIN,
                Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
            );
            let placed = RefinelPopoverLayout::placement(
                anchor_rect,
                canvas_w,
                canvas_h,
                pop_w,
                pop_h,
                self.popover_offset,
                RefinelPopoverLayout::DEFAULT_SPACING,
                RefinelPopoverLayout::DEFAULT_MARGIN,
                Some(RefinelPopoverLayout::TOP_SAFE_MARGIN),
            );
            let popover_el = inspector::render_inspector(
                &self.client,
                &mut self.inspector_ui,
                &chrome_theme,
                preview_theme.is_dark,
                &self.fonts,
                &mut self.motion,
                self.animation_paused,
                InspectorPresentation::Popover,
                placed.width,
                &self.inspector_scroll,
                &insp_inputs,
                &insp_cbs,
            );
            canvas_col = canvas_col.child(
                div()
                    .absolute()
                    .left(px(placed.origin_x))
                    .top(px(placed.origin_y))
                    .w(px(placed.width))
                    .h(px(placed.height))
                    .child(popover_el),
            );
        }

        // In-App AI Chat Panel: draggable floating Popover OR right-docked tabbed Side Panel
        let mut chat_dock_el: Option<gpui::AnyElement> = None;
        if chat_popover_visible || active_right_dock_tab == Some(RightDockTab::Chat) {
            let chat_w = if chat_popover_visible {
                chat_panel::CHAT_PANEL_WIDTH.min((canvas_w - 24.0).max(220.0))
            } else {
                right_side_w
            };
            let chat_h = (canvas_h - 66.0).clamp(280.0, 560.0);
            let chat_cbs = ChatPanelCallbacks {
                on_toggle_presentation: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            if this.client.chat_presentation == InspectorPresentation::Popover {
                                this.open_chat_docked();
                            } else {
                                this.client.chat_presentation = InspectorPresentation::Popover;
                                this.chat_popover_offset = (0.0, 0.0);
                                this.studio_state.chat_popover_offset = (0.0, 0.0);
                                if this.client.right_dock_tab == RightDockTab::Chat {
                                    this.client.right_dock_tab = RightDockTab::Edit;
                                }
                                this.schedule_studio_settings_save(50);
                                this.schedule_studio_state_save(200);
                            }
                            cx.notify();
                        });
                    })
                },
                on_start_popover_drag: {
                    let vh = view_handle.clone();
                    Rc::new(move |pos, _w, cx| {
                        vh.update(cx, |this, _| {
                            this.active_drag = Some(ActivePointerDrag::ChatPopover {
                                start_pos: pos,
                                start_offset: this.chat_popover_offset,
                            });
                        });
                    })
                },
                on_clear: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.backend.clear_chat();
                            this.client.chat_messages.clear();
                            this.client.chat_streaming_text.clear();
                            this.client.chat_active_tools.clear();
                            this.client.chat_tool_logs_expanded.clear();
                            this.client.chat_session_active = false;
                            this.client.chat_busy = false;
                            this.chat_scroll.set_offset(point(px(0.0), px(0.0)));
                            cx.notify();
                        });
                    })
                },
                on_cancel: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.backend.cancel_chat();
                            cx.notify();
                        });
                    })
                },
                on_send_prompt: {
                    let vh = view_handle.clone();
                    Rc::new(move |prompt, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.submit_chat_prompt(prompt, cx);
                        });
                    })
                },
                on_toggle_settings: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            let opening = !this.client.ai_settings_open;
                            if !opening {
                                this.flush_pending_ai_settings_save(cx);
                                this.clear_api_key_draft_input(cx);
                            }
                            this.client.ai_settings_open = opening;
                            if opening {
                                this.ai_config_draft = this.client.ai_config.clone();
                                this.pending_secret_update = SecretUpdate::Unchanged;
                                this.clear_api_key_draft_input(cx);
                                this.push_ai_draft_to_inputs(cx);
                                this.request_fetch_ai_models(false, cx);
                            }
                            cx.notify();
                        });
                    })
                },
                on_select_backend: {
                    let vh = view_handle.clone();
                    Rc::new(move |kind, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.backend = kind;
                            this.push_ai_draft_to_inputs(cx);
                            this.persist_ai_settings_now(cx);
                            this.request_fetch_ai_models(false, cx);
                            cx.notify();
                        });
                    })
                },
                on_select_cli_preset: {
                    let vh = view_handle.clone();
                    Rc::new(move |preset, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.sync_active_profiles();
                            this.ai_config_draft.apply_cli_preset(preset);
                            this.push_ai_draft_to_inputs(cx);
                            this.persist_ai_settings_now(cx);
                            this.request_fetch_ai_models(false, cx);
                            cx.notify();
                        });
                    })
                },
                on_select_model_preset: {
                    let vh = view_handle.clone();
                    Rc::new(move |model, _w, cx| {
                        vh.update(cx, |this, cx| {
                            let cur_effort =
                                this.ai_config_draft.active_effort().trim().to_string();
                            if !cur_effort.is_empty()
                                && let Some(entry) = this
                                    .client
                                    .available_models
                                    .iter()
                                    .find(|m| m.id.eq_ignore_ascii_case(model.trim()))
                                && !entry.efforts.is_empty()
                                && !entry
                                    .efforts
                                    .iter()
                                    .any(|e| e.eq_ignore_ascii_case(&cur_effort))
                            {
                                this.ai_config_draft.set_active_effort(String::new());
                            }
                            this.ai_config_draft.set_active_model(model);
                            this.push_ai_draft_to_inputs(cx);
                            this.persist_ai_settings_now(cx);
                            cx.notify();
                        });
                    })
                },
                on_select_effort: {
                    let vh = view_handle.clone();
                    Rc::new(move |effort, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_config_draft.set_active_effort(effort);
                            this.persist_ai_settings_now(cx);
                            cx.notify();
                        });
                    })
                },
                on_refresh_models: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            let _ = this.flush_pending_ai_settings_save_without_fetch(cx);
                            this.clear_api_key_draft_input(cx);
                            this.request_fetch_ai_models(true, cx);
                        });
                    })
                },
                on_toggle_key_visibility: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_key_visible = !this.ai_key_visible;
                            cx.notify();
                        });
                    })
                },
                on_clear_api_key: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.clear_api_key_draft_input(cx);
                            this.pending_secret_update = SecretUpdate::Clear;
                            this.persist_ai_settings_now(cx);
                            cx.notify();
                        });
                    })
                },
                on_toggle_advanced_settings: {
                    let vh = view_handle.clone();
                    Rc::new(move |_w, cx| {
                        vh.update(cx, |this, cx| {
                            this.ai_advanced_settings_open = !this.ai_advanced_settings_open;
                            this.schedule_studio_settings_save(50);
                            cx.notify();
                        });
                    })
                },
                on_toggle_tool_log: {
                    let vh = view_handle.clone();
                    Rc::new(move |message_id, _w, cx| {
                        vh.update(cx, |this, cx| {
                            this.client.toggle_chat_tool_log(message_id);
                            cx.notify();
                        });
                    })
                },
            };
            let chat_inputs = ChatPanelInputs {
                chat_input: &self.chat_input,
                cli_command: &self.ai_cli_cmd_input,
                cli_resume: &self.ai_cli_resume_input,
                model: &self.ai_model_input,
                api_key: &self.ai_api_key_input,
                api_base_url: &self.ai_base_url_input,
            };
            let chat_el = chat_panel::render_chat_panel(
                &self.client,
                &self.ai_config_draft,
                !self.ai_api_key_draft.trim().is_empty(),
                self.ai_key_visible,
                self.ai_advanced_settings_open,
                &chrome_theme,
                &self.fonts,
                &mut self.motion,
                self.client.chat_presentation,
                chat_w,
                &chat_inputs,
                &self.chat_scroll,
                &self.ai_settings_scroll,
                chat_h,
                !self.chat_draft.trim().is_empty(),
                self.chat_draft.clone(),
                &chat_cbs,
            );
            if chat_popover_visible {
                let (chat_x, chat_y) = chat_panel::clamp_chat_popover_origin(
                    canvas_w,
                    canvas_h,
                    chat_w,
                    chat_h,
                    self.chat_popover_offset,
                );
                canvas_col = canvas_col.child(
                    div()
                        .absolute()
                        .left(px(chat_x))
                        .top(px(chat_y))
                        .w(px(chat_w))
                        .h(px(chat_h))
                        .child(chat_el),
                );
            } else {
                chat_dock_el = Some(chat_el);
            }
        }

        // Floating Device Size Switcher Menu anchored below top-right HUD (above popovers)
        if self.viewport_menu_open && !is_comparing && !is_component_preview {
            let vh_pick = view_handle.clone();
            let menu_cbs = ViewportMenuCallbacks {
                on_select_config: Rc::new(move |cfg, window, cx| {
                    vh_pick.update(cx, |this, cx| {
                        window.focus(&this.focus_handle);
                        this.viewport_menu_open = false;
                        this.set_viewport_config(cfg, cx);
                        cx.notify();
                    });
                }),
            };
            let menu_top = if show_tab_bar { 88.0 } else { 54.0 };
            let menu_el = viewport::render_viewport_menu(
                &self.client.viewport,
                self.viewport_last_responsive_size,
                (canvas_h - menu_top - 14.0).max(200.0),
                self.fonts.mono(),
                &chrome_theme,
                &self.viewport_menu_scroll,
                &menu_cbs,
            );
            canvas_col = canvas_col.child(
                div()
                    .absolute()
                    .top(px(menu_top))
                    .right(px(12.0))
                    .child(menu_el),
            );
        }

        // Floating Inline Rich Text Formatting Bar when a range is selected during inline text editing
        if let Some(ref edit) = self.inline_text_edit
            && edit.is_text_node
        {
            let text = edit.input.read(cx).text().to_string();
            let sel_bytes = edit.input.read(cx).selected_range();
            let char_range = byte_range_to_char_range(&text, sel_bytes);
            if !char_range.is_empty()
                && let Some(geom) = self.bounds_reg.borrow().nodes.get(&edit.node_id).cloned()
            {
                let (ws_x, ws_y) = *self.workspace_origin.borrow();
                let bar_left = (f32::from(geom.bounds.origin.x) - ws_x)
                    .clamp(12.0, (canvas_w - 260.0).max(12.0));
                let raw_top = f32::from(geom.bounds.origin.y) - ws_y - 40.0;
                let bar_top = if raw_top >= 8.0 {
                    raw_top
                } else {
                    (f32::from(geom.bounds.origin.y) - ws_y
                        + f32::from(geom.bounds.size.height)
                        + 8.0)
                        .min((canvas_h - 44.0).max(8.0))
                };
                let slice = if char_range.end <= edit.char_styles.len() {
                    &edit.char_styles[char_range]
                } else {
                    &[]
                };
                let all_bold = !slice.is_empty() && slice.iter().all(|s| s.bold);
                let all_ul = !slice.is_empty() && slice.iter().all(|s| s.underline);
                let all_st = !slice.is_empty() && slice.iter().all(|s| s.strikethrough);
                let all_hl = !slice.is_empty() && slice.iter().all(|s| s.bg.is_some());

                let mut bar = div()
                    .id("inline_rich_toolbar")
                    .absolute()
                    .left(px(bar_left))
                    .top(px(bar_top))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(34.0))
                    .px(px(6.0))
                    .rounded(px(10.0))
                    .bg(chrome_theme.hud_surface)
                    .shadow(chrome_theme.hud_shadows())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

                let make_fmt_btn =
                    |id: &'static str,
                     label: &'static str,
                     active: bool,
                     patch: InlineRichStylePatch| {
                        let vh = view_handle.clone();
                        let mut el = div()
                            .id(id)
                            .w(px(26.0))
                            .h(px(24.0))
                            .rounded(px(6.0))
                            .bg(if active {
                                chrome_theme.accent
                            } else {
                                chrome_theme.control_fill
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(if id == "rich_bold" {
                                FontWeight::BOLD
                            } else {
                                FontWeight::SEMIBOLD
                            })
                            .text_color(if active {
                                chrome_theme.on_accent
                            } else {
                                chrome_theme.text_primary
                            })
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                vh.update(cx, |this, cx| {
                                    this.apply_inline_rich_format(patch.clone(), window, cx);
                                });
                            });
                        if id == "rich_ul" {
                            el = el.underline();
                        } else if id == "rich_st" {
                            el = el.line_through();
                        }
                        el.child(label)
                    };

                bar = bar
                    .child(make_fmt_btn(
                        "rich_bold",
                        "B",
                        all_bold,
                        InlineRichStylePatch::ToggleBold,
                    ))
                    .child(make_fmt_btn(
                        "rich_ul",
                        "U",
                        all_ul,
                        InlineRichStylePatch::ToggleUnderline,
                    ))
                    .child(make_fmt_btn(
                        "rich_st",
                        "S",
                        all_st,
                        InlineRichStylePatch::ToggleStrikethrough,
                    ))
                    .child(make_fmt_btn(
                        "rich_hl",
                        "H",
                        all_hl,
                        InlineRichStylePatch::ToggleHighlight,
                    ));

                // Theme color swatches (up to 4) + color reset
                if let Some(snap) = self.client.snapshot.as_ref() {
                    let is_dark = preview_theme.is_dark;
                    for tok in snap.tokens.colors.iter().take(4) {
                        let hex = if is_dark { &tok.dark } else { &tok.light };
                        let swatch = theme::parse_hex_hsla(hex).unwrap_or(chrome_theme.accent);
                        let tok_ref = format!(":color/{}", tok.name);
                        let vh = view_handle.clone();
                        bar = bar.child(
                            div()
                                .id(SharedString::from(format!("rich_col:{}", tok.name)))
                                .w(px(18.0))
                                .h(px(18.0))
                                .rounded_full()
                                .bg(swatch)
                                .shadow(chrome_theme.knob_shadows())
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                    cx.stop_propagation();
                                    vh.update(cx, |this, cx| {
                                        this.apply_inline_rich_format(
                                            InlineRichStylePatch::SetColor(Some(tok_ref.clone())),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        );
                    }
                }
                let vh_reset = view_handle.clone();
                bar = bar.child(
                    div()
                        .id("rich_col_reset")
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded_full()
                        .bg(chrome_theme.control_fill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cx.stop_propagation();
                            vh_reset.update(cx, |this, cx| {
                                this.apply_inline_rich_format(
                                    InlineRichStylePatch::SetColor(None),
                                    window,
                                    cx,
                                );
                            });
                        })
                        .child(lucide_icon(Icon::CloseX, 11.0, chrome_theme.text_secondary)),
                );

                canvas_col = canvas_col.child(bar);
            }
        }

        // Right-Click Context Menu (`この要素を編集`)
        if let Some(ref menu) = self.context_menu {
            let (canvas_origin_x, _) = *self.workspace_origin.borrow();
            canvas_col = canvas_col.child(self.render_context_menu(
                menu,
                &chrome_theme,
                canvas_origin_x,
                canvas_w,
                canvas_h,
                cx,
            ));
        }

        // Toast Pill at bottom-center of canvas
        if let Some(ref toast) = self.client.toast {
            canvas_col = canvas_col.child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(14.0))
                            .py(px(7.0))
                            .rounded_full()
                            .bg(chrome_theme.hud_surface)
                            .shadow(chrome_theme.hud_shadows())
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(chrome_theme.text_primary)
                            .child(toast.message.clone()),
                    ),
            );
        }

        // Root Row: Left Tool Rail + Optional Docked Left Drawer + Canvas Column + Optional Right-Hand Tabbed Dock
        let mut root = div()
            .id("refinel_studio_root")
            .key_context("StudioRoot")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_row()
            .w_full()
            .h_full()
            .font_family(ui_font_family())
            .bg(chrome_theme.canvas_bg)
            .on_key_down(cx.listener(Self::on_root_key_down))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .on_mouse_move(cx.listener(Self::on_root_mouse_move))
            .capture_any_mouse_down(cx.listener(Self::on_root_capture_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_root_mouse_up))
            .on_action(cx.listener(Self::action_toggle_edit_mode))
            .on_action(cx.listener(Self::action_undo))
            .on_action(cx.listener(Self::action_redo))
            .on_action(cx.listener(Self::action_escape))
            .on_action(cx.listener(Self::action_delete_selected_node))
            .on_action(cx.listener(Self::action_close_active_tab))
            .on_action(cx.listener(Self::action_quit))
            .on_action(cx.listener(Self::action_restart));

        root = root.child(left_rail_el);
        if let Some(drawer_el) = docked_drawer_el {
            root = root.child(drawer_el);
        }
        root = root.child(canvas_col);

        if right_dock_visible {
            let mut dock = div()
                .id("refinel_right_dock")
                .flex()
                .flex_col()
                .w(px(right_side_w))
                .h_full()
                .flex_shrink_0()
                .bg(chrome_theme.side_panel_surface)
                .shadow(chrome_theme.side_panel_shadows())
                .overflow_hidden();
            if right_dock_has_tabs {
                let vh_tab = view_handle.clone();
                let active_idx = usize::from(active_right_dock_tab == Some(RightDockTab::Chat));
                let tabs_w = (right_side_w - 24.0).max(120.0);
                dock = dock.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pt(px(10.0))
                        .pb(px(6.0))
                        .child(widgets::icon_segmented_control(
                            "right_dock_tabs",
                            "right_dock_tab",
                            &[(Icon::Edit, "編集"), (Icon::Sparkles, "AI")],
                            active_idx,
                            tabs_w,
                            34.0,
                            11.0,
                            widgets::SegmentStyle::Accent,
                            &chrome_theme,
                            &mut self.motion,
                            move |idx, window, cx| {
                                let tab = if idx == 0 {
                                    RightDockTab::Edit
                                } else {
                                    RightDockTab::Chat
                                };
                                vh_tab.update(cx, |this, cx| {
                                    window.focus(&this.focus_handle);
                                    this.set_right_dock_tab(tab);
                                    cx.notify();
                                });
                            },
                        )),
                );
            }
            match active_right_dock_tab {
                Some(RightDockTab::Edit) => {
                    let side_el = inspector::render_inspector(
                        &self.client,
                        &mut self.inspector_ui,
                        &chrome_theme,
                        preview_theme.is_dark,
                        &self.fonts,
                        &mut self.motion,
                        self.animation_paused,
                        InspectorPresentation::SidePanel,
                        right_side_w,
                        &self.inspector_scroll,
                        &insp_inputs,
                        &insp_cbs,
                    );
                    dock = dock.child(side_el);
                }
                Some(RightDockTab::Chat) => {
                    if let Some(chat_el) = chat_dock_el {
                        dock = dock.child(chat_el);
                    }
                }
                None => {}
            }
            root = root.child(dock);
        }

        // Request next animation frame only while springs or canvas animations are active (0% idle CPU!)
        if self.motion.should_repaint() || has_live_animations {
            window.request_animation_frame();
        }

        root
    }
}
