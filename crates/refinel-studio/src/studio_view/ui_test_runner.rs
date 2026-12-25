use super::*;

impl StudioView {
    pub(super) fn step_ui_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut driver) = self.ui_test.take() else {
            return;
        };
        if let Some(step) = driver.current_step() {
            match step {
                TestStep::WaitConnected { timeout_ms } => {
                    let ok = self.client.snapshot.is_some();
                    driver.poll_wait_condition(ok, timeout_ms, "snapshot");
                }
                TestStep::ResizeWindow { width, height } => {
                    window.resize(size(px(width), px(height)));
                    driver.advance();
                }
                TestStep::SetState { name, value } => {
                    self.backend.send(ClientMessage::SetState { name, value });
                    driver.advance();
                }
                TestStep::SelectScreen { screen } => {
                    self.backend.send(ClientMessage::SelectScreen { screen });
                    driver.advance();
                }
                TestStep::NavigateBack => {
                    self.backend.send(ClientMessage::NavigateBack);
                    driver.advance();
                }
                TestStep::InvokeAction { name, times } => {
                    for _ in 0..times {
                        self.backend.send(ClientMessage::InvokeAction {
                            action: name.clone(),
                            args: Vec::new(),
                        });
                    }
                    driver.advance();
                }
                TestStep::CommitEdit { ops } => {
                    self.send_commit_ops(ops);
                    driver.advance();
                }
                TestStep::SetEditMode { enabled } => {
                    self.client.is_pinned_edit_mode = enabled;
                    driver.advance();
                }
                TestStep::SimulateModifiers { alt } => {
                    self.ui_test_option_held = alt;
                    self.set_option_held_state(alt, cx);
                    driver.advance();
                }
                TestStep::SimulateClickNode { node_id, alt } => {
                    self.ui_test_option_held = alt;
                    self.set_option_held_state(alt, cx);
                    let maybe_pos = self.bounds_reg.borrow().nodes.get(&node_id).map(|g| {
                        (
                            f32::from(g.bounds.origin.x + g.bounds.size.width * 0.5) as f64,
                            f32::from(g.bounds.origin.y + g.bounds.size.height * 0.5) as f64,
                        )
                    });
                    if let Some((x, y)) = maybe_pos {
                        let win_h = f32::from(window.viewport_size().height) as f64;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await;
                            theme::dispatch_ui_test_left_click(x, y, win_h, alt);
                        })
                        .detach();
                    } else {
                        eprintln!("[ui-test] node '{node_id}' not found in bounds registry");
                    }
                    driver.advance();
                }
                TestStep::SimulateDoubleClickNode { node_id, alt } => {
                    self.ui_test_option_held = alt;
                    self.set_option_held_state(alt, cx);
                    let maybe_pos = self.bounds_reg.borrow().nodes.get(&node_id).map(|g| {
                        (
                            f32::from(g.bounds.origin.x + g.bounds.size.width * 0.5) as f64,
                            f32::from(g.bounds.origin.y + g.bounds.size.height * 0.5) as f64,
                        )
                    });
                    if let Some((x, y)) = maybe_pos {
                        let win_h = f32::from(window.viewport_size().height) as f64;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await;
                            theme::dispatch_ui_test_double_click(x, y, win_h, alt);
                        })
                        .detach();
                    } else {
                        eprintln!("[ui-test] node '{node_id}' not found in bounds registry");
                    }
                    driver.advance();
                }
                TestStep::SimulateRightClickNode { node_id } => {
                    let maybe_pos = self.bounds_reg.borrow().nodes.get(&node_id).map(|g| {
                        (
                            f32::from(g.bounds.origin.x + g.bounds.size.width * 0.5) as f64,
                            f32::from(g.bounds.origin.y + g.bounds.size.height * 0.5) as f64,
                        )
                    });
                    if let Some((x, y)) = maybe_pos {
                        let win_h = f32::from(window.viewport_size().height) as f64;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await;
                            theme::dispatch_ui_test_right_click(x, y, win_h);
                        })
                        .detach();
                    } else {
                        eprintln!("[ui-test] node '{node_id}' not found in bounds registry");
                    }
                    driver.advance();
                }
                TestStep::SimulateClickContextMenuDelete => {
                    if let Some(menu) = self.context_menu.clone() {
                        let win_size = window.viewport_size();
                        let win_w = f32::from(win_size.width).max(320.0);
                        let win_h = f32::from(win_size.height).max(240.0);
                        let (canvas_origin_x, _) = *self.workspace_origin.borrow();
                        let is_comparing = self.client.is_comparing_variants();
                        let right_dock_visible = self.client.right_dock_is_visible(is_comparing);
                        let requested_right_w = if right_dock_visible {
                            if self.client.chat_is_docked() {
                                chat_panel::CHAT_PANEL_WIDTH
                            } else {
                                RefinelPopoverLayout::DEFAULT_WIDTH
                            }
                        } else {
                            0.0
                        };
                        let layout = InsetWorkspaceLayout::compute(
                            win_w,
                            canvas_origin_x,
                            requested_right_w,
                        );
                        let canvas_w = layout.canvas_width;
                        let layout = self.context_menu_layout(
                            &menu,
                            canvas_origin_x,
                            canvas_w,
                            win_h,
                        );
                        if layout.can_delete {
                            let click_x =
                                (canvas_origin_x + layout.x + layout.menu_w * 0.5) as f64;
                            let click_y = (layout.y + layout.delete_offset_y()) as f64;
                            let win_h_f64 = win_h as f64;
                            cx.spawn(async move |_, cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(1))
                                    .await;
                                theme::dispatch_ui_test_left_click(
                                    click_x,
                                    click_y,
                                    win_h_f64,
                                    false,
                                );
                            })
                            .detach();
                        } else {
                            eprintln!(
                                "[ui-test] context menu for '{}' has no delete item",
                                menu.node_id
                            );
                        }
                    } else {
                        eprintln!("[ui-test] context menu is not open");
                    }
                    driver.advance();
                }
                TestStep::SimulateClickContextMenuDecompose => {
                    if let Some(menu) = self.context_menu.clone() {
                        let win_size = window.viewport_size();
                        let win_w = f32::from(win_size.width).max(320.0);
                        let win_h = f32::from(win_size.height).max(240.0);
                        let (canvas_origin_x, _) = *self.workspace_origin.borrow();
                        let is_comparing = self.client.is_comparing_variants();
                        let right_dock_visible = self.client.right_dock_is_visible(is_comparing);
                        let requested_right_w = if right_dock_visible {
                            if self.client.chat_is_docked() {
                                chat_panel::CHAT_PANEL_WIDTH
                            } else {
                                RefinelPopoverLayout::DEFAULT_WIDTH
                            }
                        } else {
                            0.0
                        };
                        let ws_layout = InsetWorkspaceLayout::compute(
                            win_w,
                            canvas_origin_x,
                            requested_right_w,
                        );
                        let canvas_w = ws_layout.canvas_width;
                        let layout = self.context_menu_layout(
                            &menu,
                            canvas_origin_x,
                            canvas_w,
                            win_h,
                        );
                        if layout.can_decompose {
                            let click_x =
                                (canvas_origin_x + layout.x + layout.menu_w * 0.5) as f64;
                            let click_y = (layout.y + layout.decompose_offset_y()) as f64;
                            let win_h_f64 = win_h as f64;
                            cx.spawn(async move |_, cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(1))
                                    .await;
                                theme::dispatch_ui_test_left_click(
                                    click_x,
                                    click_y,
                                    win_h_f64,
                                    false,
                                );
                            })
                            .detach();
                        } else {
                            eprintln!(
                                "[ui-test] context menu for '{}' has no decompose item",
                                menu.node_id
                            );
                        }
                    } else {
                        eprintln!("[ui-test] context menu is not open");
                    }
                    driver.advance();
                }
                TestStep::SimulateClickPoint { x, y } => {
                    let win_h = f32::from(window.viewport_size().height) as f64;
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1))
                            .await;
                        theme::dispatch_ui_test_left_click(x, y, win_h, false);
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::SimulateDragPoint { x1, y1, x2, y2 } => {
                    let win_h = f32::from(window.viewport_size().height) as f64;
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1))
                            .await;
                        theme::dispatch_ui_test_pointer(
                            theme::UiTestPointerEvent::Move,
                            x1,
                            y1,
                            win_h,
                        );
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        theme::dispatch_ui_test_pointer(
                            theme::UiTestPointerEvent::LeftDown,
                            x1,
                            y1,
                            win_h,
                        );
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                        let steps = 12usize;
                        for i in 1..=steps {
                            let t = i as f64 / steps as f64;
                            theme::dispatch_ui_test_pointer(
                                theme::UiTestPointerEvent::LeftDrag,
                                x1 + (x2 - x1) * t,
                                y1 + (y2 - y1) * t,
                                win_h,
                            );
                            cx.background_executor()
                                .timer(Duration::from_millis(16))
                                .await;
                        }
                        theme::dispatch_ui_test_pointer(
                            theme::UiTestPointerEvent::LeftUp,
                            x2,
                            y2,
                            win_h,
                        );
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::SimulateSpacingHandle { kind, mode, dx, dy } => {
                    let target_kind = if kind.eq_ignore_ascii_case("gap") {
                        SpacingHandleKind::Gap
                    } else {
                        SpacingHandleKind::Padding
                    };
                    let maybe_pos = self
                        .bounds_reg
                        .borrow()
                        .spacing_handles
                        .iter()
                        .find(|(k, _)| *k == target_kind)
                        .map(|(_, b)| {
                            (
                                f32::from(b.origin.x + b.size.width * 0.5) as f64,
                                f32::from(b.origin.y + b.size.height * 0.5) as f64,
                            )
                        });
                    if let Some((x, y)) = maybe_pos {
                        let win_h = f32::from(window.viewport_size().height) as f64;
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(1))
                                .await;
                            match mode.as_str() {
                                "hover" => {
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::Move,
                                        x,
                                        y,
                                        win_h,
                                    );
                                }
                                "drag_hold" => {
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::Move,
                                        x,
                                        y,
                                        win_h,
                                    );
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::LeftDown,
                                        x,
                                        y,
                                        win_h,
                                    );
                                    cx.background_executor()
                                        .timer(Duration::from_millis(16))
                                        .await;
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::LeftDrag,
                                        x + dx,
                                        y + dy,
                                        win_h,
                                    );
                                }
                                "release" => {
                                    theme::dispatch_ui_test_pointer(
                                        theme::UiTestPointerEvent::LeftUp,
                                        x + dx,
                                        y + dy,
                                        win_h,
                                    );
                                }
                                _ => {}
                            }
                        })
                        .detach();
                    } else {
                        eprintln!("[ui-test] spacing handle '{kind}' not found in bounds registry");
                    }
                    driver.advance();
                }
                TestStep::FocusInspectorInput { key } => {
                    if let Some(entity) = self.inspector_inputs.get(&key) {
                        let handle = entity.read(cx).focus_handle(cx);
                        window.focus(&handle);
                    } else {
                        eprintln!("[ui-test] inspector input '{key}' not found");
                    }
                    driver.advance();
                }
                TestStep::AssertState {
                    is_option_held,
                    is_edit_mode,
                    selected_node_id,
                    inline_edit_node_id,
                    inline_edit_text,
                    count,
                    tasks_len,
                    draft_title,
                    error_message,
                    input_target,
                    input_text,
                    window_width,
                    window_height,
                    viewport_mode,
                    viewport_width,
                    viewport_height,
                    viewport_menu_open,
                    toast,
                    animation_paused,
                    motion_keyframe_count,
                    motion_selected_keyframe,
                    motion_animate,
                    motion_keyframes,
                    motion_easing,
                    screen,
                    can_go_back,
                    node_exists,
                    node_absent,
                    context_menu_open,
                } => {
                    let mut failures = Vec::new();
                    if let Some(expected) = is_option_held
                        && self.client.is_option_held != expected
                    {
                        failures.push(format!(
                            "is_option_held expected {expected}, got {}",
                            self.client.is_option_held
                        ));
                    }
                    if let Some(expected) = is_edit_mode
                        && self.client.is_edit_mode() != expected
                    {
                        failures.push(format!(
                            "is_edit_mode expected {expected}, got {}",
                            self.client.is_edit_mode()
                        ));
                    }
                    if let Some(ref expected) = selected_node_id
                        && &self.client.selected_node_id != expected
                    {
                        failures.push(format!(
                            "selected_node_id expected {expected:?}, got {:?}",
                            self.client.selected_node_id
                        ));
                    }
                    if let Some(ref expected) = inline_edit_node_id {
                        let actual = self
                            .inline_text_edit
                            .as_ref()
                            .map(|edit| edit.node_id.clone());
                        if &actual != expected {
                            failures.push(format!(
                                "inline_edit_node_id expected {expected:?}, got {actual:?}"
                            ));
                        }
                    }
                    if let Some(ref expected) = inline_edit_text {
                        let actual = self
                            .inline_text_edit
                            .as_ref()
                            .map(|edit| edit.input.read(cx).text().to_string());
                        if actual.as_deref() != Some(expected.as_str()) {
                            failures.push(format!(
                                "inline_edit_text expected Some({expected:?}), got {actual:?}"
                            ));
                        }
                    }
                    if let Some(expected_count) = count {
                        let actual_count = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("count"))
                            .and_then(|v| match v {
                                RuntimeValue::Int(n) => Some(*n),
                                _ => None,
                            });
                        if actual_count != Some(expected_count) {
                            failures.push(format!(
                                "count expected Some({expected_count}), got {actual_count:?}"
                            ));
                        }
                    }
                    if let Some(expected_len) = tasks_len {
                        let actual_len = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("tasks"))
                            .and_then(|v| match v {
                                RuntimeValue::List(items) => Some(items.len()),
                                _ => None,
                            });
                        if actual_len != Some(expected_len) {
                            failures.push(format!(
                                "tasks_len expected Some({expected_len}), got {actual_len:?}"
                            ));
                        }
                    }
                    if let Some(ref expected_draft) = draft_title {
                        let actual_draft = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("draft-title"))
                            .and_then(RuntimeValue::as_str);
                        if actual_draft != Some(expected_draft.as_str()) {
                            failures.push(format!(
                                "draft_title expected Some({expected_draft:?}), got {actual_draft:?}"
                            ));
                        }
                    }
                    if let Some(ref expected_err) = error_message {
                        let actual_err = self
                            .client
                            .snapshot
                            .as_ref()
                            .and_then(|s| s.state.get("error-message"))
                            .and_then(RuntimeValue::as_str);
                        if actual_err != Some(expected_err.as_str()) {
                            failures.push(format!(
                                "error_message expected Some({expected_err:?}), got {actual_err:?}"
                            ));
                        }
                    }
                    if let (Some(target), Some(expected_text)) = (&input_target, &input_text)
                    {
                        let actual_text = match target.as_str() {
                            "chat" => Some(self.chat_input.read(cx).text().to_string()),
                            "node_ai" => Some(self.node_ai_input.read(cx).text().to_string()),
                            other if other.starts_with("tf:") => self
                                .canvas_text_inputs
                                .get(other)
                                .map(|e| e.read(cx).text().to_string()),
                            other => self
                                .inspector_inputs
                                .get(other)
                                .map(|e| e.read(cx).text().to_string()),
                        };
                        if actual_text.as_deref() != Some(expected_text.as_str()) {
                            failures.push(format!(
                                "input '{target}' expected Some({expected_text:?}), got {actual_text:?}"
                            ));
                        }
                    }
                    let vp = window.viewport_size();
                    if let Some(expected_w) = window_width {
                        let actual_w = f32::from(vp.width);
                        if (actual_w - expected_w).abs() > 1.5 {
                            failures.push(format!(
                                "window_width expected {expected_w:.1}, got {actual_w:.1}"
                            ));
                        }
                    }
                    if let Some(expected_h) = window_height {
                        let actual_h = f32::from(vp.height);
                        if (actual_h - expected_h).abs() > 1.5 {
                            failures.push(format!(
                                "window_height expected {expected_h:.1}, got {actual_h:.1}"
                            ));
                        }
                    }
                    if let Some(ref expected_mode) = viewport_mode {
                        let actual_mode = self.client.viewport.mode_tag();
                        if actual_mode != expected_mode.as_str() {
                            failures.push(format!(
                                "viewport_mode expected {expected_mode:?}, got {actual_mode:?}"
                            ));
                        }
                    }
                    if let Some(expected_vw) = viewport_width {
                        let actual_vw = self.client.viewport.active_size().map(|(w, _)| w);
                        if actual_vw != Some(expected_vw) {
                            failures.push(format!(
                                "viewport_width expected Some({expected_vw}), got {actual_vw:?}"
                            ));
                        }
                    }
                    if let Some(expected_vh) = viewport_height {
                        let actual_vh = self.client.viewport.active_size().map(|(_, h)| h);
                        if actual_vh != Some(expected_vh) {
                            failures.push(format!(
                                "viewport_height expected Some({expected_vh}), got {actual_vh:?}"
                            ));
                        }
                    }
                    if let Some(expected_open) = viewport_menu_open
                        && self.viewport_menu_open != expected_open
                    {
                        failures.push(format!(
                            "viewport_menu_open expected {expected_open}, got {}",
                            self.viewport_menu_open
                        ));
                    }
                    if let Some(ref expected_toast) = toast {
                        let actual_toast = self.client.toast.as_ref().map(|t| t.message.as_str());
                        if actual_toast != Some(expected_toast.as_str()) {
                            failures.push(format!(
                                "toast expected Some({expected_toast:?}), got {actual_toast:?}"
                            ));
                        }
                    }
                    if let Some(expected) = animation_paused
                        && self.animation_paused != expected
                    {
                        failures.push(format!(
                            "animation_paused expected {expected}, got {}",
                            self.animation_paused
                        ));
                    }
                    let selected_props = self
                        .client
                        .selected_node()
                        .map(|node| self.client.effective_props(node));
                    let actual_keyframes = selected_props.as_ref().and_then(|props| {
                        if let Some(spec) = AnimationSpec::from_resolved_props(props)
                            && spec.is_custom()
                        {
                            return Some(format_keyframes(&spec.keyframes));
                        }
                        props.get("keyframes").and_then(|value| match value {
                            ResolvedPropValue::String { value } => Some(value.clone()),
                            _ => None,
                        })
                    });
                    let actual_kf_count = actual_keyframes
                        .as_deref()
                        .and_then(|raw| parse_keyframes(raw).ok())
                        .map(|kfs| kfs.len())
                        .unwrap_or(0);
                    if let Some(expected) = motion_keyframe_count
                        && actual_kf_count != expected
                    {
                        failures.push(format!(
                            "motion_keyframe_count expected {expected}, got {actual_kf_count}"
                        ));
                    }
                    if let Some(expected) = motion_selected_keyframe {
                        let actual_selected = self
                            .client
                            .selected_node()
                            .map(|node| {
                                self.inspector_ui
                                    .selected_keyframe(&node.id, actual_kf_count)
                            })
                            .unwrap_or(0);
                        if actual_selected != expected {
                            failures.push(format!(
                                "motion_selected_keyframe expected {expected}, got {actual_selected}"
                            ));
                        }
                    }
                    if let Some(expected) = motion_animate {
                        let actual_animate = selected_props.as_ref().and_then(|props| {
                            match props.get("animate") {
                                Some(ResolvedPropValue::Keyword { value }) => {
                                    Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
                                }
                                Some(ResolvedPropValue::String { value }) => {
                                    Some(value.trim().trim_start_matches(':').to_ascii_lowercase())
                                }
                                _ => None,
                            }
                        });
                        if actual_animate != expected {
                            failures.push(format!(
                                "motion_animate expected {expected:?}, got {actual_animate:?}"
                            ));
                        }
                    }
                    if let Some(ref expected) = motion_keyframes
                        && actual_keyframes.as_deref() != Some(expected.as_str())
                    {
                        failures.push(format!(
                            "motion_keyframes expected Some({expected:?}), got {actual_keyframes:?}"
                        ));
                    }
                    if let Some(ref expected) = motion_easing {
                        let actual_easing = selected_props.as_ref().and_then(|props| {
                            match props.get("easing") {
                                Some(ResolvedPropValue::Keyword { value }) => {
                                    Some(value.trim().trim_start_matches(':').to_string())
                                }
                                Some(ResolvedPropValue::String { value }) => Some(value.clone()),
                                _ => None,
                            }
                        });
                        if actual_easing.as_deref() != Some(expected.as_str()) {
                            failures.push(format!(
                                "motion_easing expected Some({expected:?}), got {actual_easing:?}"
                            ));
                        }
                    }
                    if let Some(ref expected) = screen {
                        let actual = self
                            .client
                            .snapshot
                            .as_ref()
                            .map(|s| s.screen.as_str())
                            .unwrap_or("");
                        if actual != expected {
                            failures.push(format!("screen expected '{expected}', got '{actual}'"));
                        }
                    }
                    if let Some(expected) = can_go_back {
                        let actual = self
                            .client
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.can_go_back);
                        if actual != expected {
                            failures.push(format!(
                                "can_go_back expected {expected}, got {actual}"
                            ));
                        }
                    }
                    if let Some(ref expected_id) = node_exists {
                        let found = self
                            .client
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.tree.find_by_id(expected_id).is_some());
                        if !found {
                            failures.push(format!("expected node '{expected_id}' to exist"));
                        }
                    }
                    if let Some(ref absent_id) = node_absent {
                        let found = self
                            .client
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.tree.find_by_id(absent_id).is_some());
                        if found {
                            failures.push(format!("expected node '{absent_id}' to be absent"));
                        }
                    }
                    if let Some(expected) = context_menu_open {
                        let actual = self.context_menu.is_some();
                        if actual != expected {
                            failures.push(format!(
                                "context_menu_open expected {expected}, got {actual}"
                            ));
                        }
                    }
                    if !failures.is_empty() {
                        eprintln!("[ui-test] ASSERTION FAILED: {}", failures.join("; "));
                        std::process::exit(1);
                    }
                    eprintln!(
                        "[ui-test] assert_state OK (option_held={}, edit_mode={}, selected={:?})",
                        self.client.is_option_held,
                        self.client.is_edit_mode(),
                        self.client.selected_node_id
                    );
                    driver.advance();
                }
                TestStep::AssertNodeSize {
                    node_id,
                    width,
                    height,
                    tolerance,
                } => {
                    let bounds = self
                        .bounds_reg
                        .borrow()
                        .nodes
                        .get(&node_id)
                        .map(|g| g.bounds);
                    let Some(bounds) = bounds else {
                        eprintln!("[ui-test] ASSERTION FAILED: node '{node_id}' missing from bounds registry");
                        std::process::exit(1);
                    };
                    let actual_w = f32::from(bounds.size.width);
                    let actual_h = f32::from(bounds.size.height);
                    let mut failures = Vec::new();
                    if let Some(exp_w) = width
                        && (actual_w - exp_w).abs() > tolerance
                    {
                        failures.push(format!(
                            "width expected {exp_w} +/- {tolerance}, got {actual_w}"
                        ));
                    }
                    if let Some(exp_h) = height
                        && (actual_h - exp_h).abs() > tolerance
                    {
                        failures.push(format!(
                            "height expected {exp_h} +/- {tolerance}, got {actual_h}"
                        ));
                    }
                    if !failures.is_empty() {
                        eprintln!(
                            "[ui-test] ASSERTION FAILED for '{node_id}': {}",
                            failures.join("; ")
                        );
                        std::process::exit(1);
                    }
                    eprintln!(
                        "[ui-test] assert_node_size OK (node_id={node_id}, w={actual_w:.2}, h={actual_h:.2})"
                    );
                    driver.advance();
                }
                TestStep::SimulateEnterKey => {
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        theme::dispatch_ui_test_enter_key();
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::SimulateBackspaceKey => {
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(20))
                            .await;
                        theme::dispatch_ui_test_backspace_key();
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::Undo => {
                    self.action_undo(&StudioUndo, window, cx);
                    driver.advance();
                }
                TestStep::RestartStudio => {
                    let _ = self.request_dev_studio_restart(window, cx);
                    driver.advance();
                }
                TestStep::SetTheme { pref } => {
                    self.client.color_scheme_pref = pref;
                    driver.advance();
                }
                TestStep::SetViewport { config } => {
                    window.focus(&self.focus_handle);
                    self.set_viewport_config(config, cx);
                    self.viewport_menu_open = false;
                    driver.advance();
                }
                TestStep::SetViewportMenuOpen { open } => {
                    self.viewport_menu_open = open;
                    driver.advance();
                }
                TestStep::RotateViewport => {
                    let rotated = self.client.viewport.rotated();
                    self.set_viewport_config(rotated, cx);
                    driver.advance();
                }
                TestStep::SetPresentation { presentation } => {
                    if self.client.presentation != presentation {
                        self.client.presentation = presentation;
                        self.popover_offset = (0.0, 0.0);
                    }
                    if presentation == InspectorPresentation::SidePanel {
                        self.client.right_dock_tab = RightDockTab::Edit;
                        self.client.edit_panel_open = true;
                    }
                    driver.advance();
                }
                TestStep::SelectNode { node_id } => {
                    self.finish_inline_text_edit(cx);
                    self.select_node(node_id, None, None);
                    self.last_selected_node = self.client.selected_node_id.clone();
                    self.last_selected_property = self.client.selected_property.clone();
                    let node = self.client.selected_node().cloned();
                    self.inspector_ui.on_selection_changed(node.as_ref(), None);
                    self.icon_search_draft.clear();
                    self.icon_search_query.clear();
                    self.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                    self.style_search_draft.clear();
                    self.style_search_query.clear();
                    self.style_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                    self.close_trigger_target_menu(cx);
                    self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::SelectEditPane { pane } => {
                    match pane.trim().to_ascii_lowercase().as_str() {
                        "element" | "node" | "要素" | "個別編集" => {
                            if self.client.left_drawer.is_editor() {
                                self.set_left_drawer(LeftDrawerKind::None, Some(window), cx);
                            }
                            self.client.right_dock_tab = RightDockTab::Edit;
                            self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                        }
                        other => {
                            if let Some(drawer) = LeftDrawerKind::parse(other) {
                                self.set_left_drawer(drawer, Some(window), cx);
                            }
                        }
                    }
                    driver.advance();
                }
                TestStep::SelectStyle { style } => {
                    self.inspector_ui.selected_style = Some(style);
                    self.set_left_drawer(LeftDrawerKind::Styles, Some(window), cx);
                    driver.advance();
                }
                TestStep::SelectNodeState { state } => {
                    if let Some(node) = self.client.selected_node().cloned() {
                        let edit_id = crate::backend::editable_node_id(&node).to_string();
                        self.inspector_ui.set_node_state(&edit_id, state);
                        self.sync_preview_node_state();
                    }
                    driver.advance();
                }
                TestStep::TogglePropStateOverride { prop, enabled } => {
                    if let Some(node) = self.client.selected_node().cloned()
                        && let Some(state_name) = self.inspector_ui.active_node_state(&node)
                    {
                        let edit_id = crate::backend::editable_node_id(&node).to_string();
                        self.toggle_prop_state_override(&edit_id, &state_name, &prop, enabled);
                    }
                    driver.advance();
                }
                TestStep::ToggleStateMenu { open } => {
                    self.inspector_ui.state_menu_open = open;
                    self.inspector_ui
                        .state_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::ToggleStatePropMenu { open } => {
                    self.inspector_ui.state_prop_menu_open = open;
                    driver.advance();
                }
                TestStep::SelectCategory { category } => {
                    if let Some(cat) = InspectorCategory::parse(&category) {
                        self.inspector_ui.set_category(cat);
                        self.inspector_scroll.set_offset(point(px(0.0), px(0.0)));
                    }
                    driver.advance();
                }
                TestStep::ExpandColorPicker { prop } => {
                    if let Some(raw_node) = self.client.selected_node() {
                        let selected_state = self.inspector_ui.active_node_state(raw_node);
                        let (node, _) = inspector::resolve_editing_node(
                            raw_node,
                            selected_state.as_deref(),
                        );
                        let picker_key = match node.props.iter().find(|p| p.name == prop) {
                            Some(resolved_prop) => match &resolved_prop.provenance {
                                PropProvenance::Token { category, .. } if category == "color" => {
                                    format!("detach_color:{}:{}", node.id, resolved_prop.name)
                                }
                                _ => format!("lit_color:{}:{}", node.id, resolved_prop.name),
                            },
                            None => format!("lit_color:{}:{}", node.id, prop),
                        };
                        self.inspector_ui.expand_color_picker(picker_key);
                    }
                    driver.advance();
                }
                TestStep::ExpandThemeColor { token, mode } => {
                    let is_dark = mode == "dark";
                    let mode_key = if is_dark { "dark" } else { "light" };
                    self.inspector_ui.selected_theme_color = Some(token.clone());
                    self.inspector_ui.theme_color_is_dark = Some(is_dark);
                    self.inspector_ui
                        .expand_color_picker(format!("tok_color:theme:{mode_key}:{token}"));
                    driver.advance();
                }
                TestStep::ExpandThemeMenu { category, open } => {
                    self.inspector_ui.theme_token_menu_open = if open { Some(category) } else { None };
                    self.inspector_ui
                        .theme_token_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::SelectThemeToken { category, token } => {
                    self.inspector_ui
                        .set_selected_theme_token(category, Some(token.clone()));
                    self.inspector_ui.theme_token_menu_open = None;
                    self.sync_theme_token_name_input(category, Some(&token), cx);
                    driver.advance();
                }
                TestStep::AddThemeToken { category } => {
                    self.add_theme_token(category, window, cx);
                    driver.advance();
                }
                TestStep::DeleteThemeToken { category, token } => {
                    self.delete_theme_token(category, token, window, cx);
                    driver.advance();
                }
                TestStep::ExpandIconMenu { open } => {
                    if open && let Some(node) = self.client.selected_node() {
                        self.inspector_ui.icon_menu_open_key = Some(format!("{}:icon", node.id));
                        let handle = self.icon_search_input.read(cx).focus_handle(cx);
                        window.focus(&handle);
                    } else {
                        self.inspector_ui.icon_menu_open_key = None;
                        self.icon_search_draft.clear();
                        self.icon_search_query.clear();
                        self.icon_search_input.update(cx, |inp, cx| inp.set_text("", cx));
                    }
                    self.inspector_ui
                        .icon_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::ExpandFontMenu { open } => {
                    if open && let Some(node) = self.client.selected_node() {
                        self.inspector_ui.font_menu_open_key = Some(format!("{}:font", node.id));
                    } else {
                        self.inspector_ui.font_menu_open_key = None;
                    }
                    self.inspector_ui
                        .font_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    driver.advance();
                }
                TestStep::SimulateScrollFontDrawer {
                    target,
                    delta_y,
                    y_fraction,
                    steps,
                } => {
                    let bounds = if target == "inspector" {
                        self.inspector_scroll.bounds()
                    } else {
                        self.inspector_ui.font_drawer_scroll.bounds()
                    };
                    let pos = point(
                        bounds.origin.x + bounds.size.width * 0.5,
                        bounds.origin.y + bounds.size.height * y_fraction.clamp(0.05, 0.95),
                    );
                    let steps = steps.max(1);
                    let win_h = f32::from(window.viewport_size().height) as f64;
                    let sx = f32::from(pos.x) as f64;
                    let sy = f32::from(pos.y) as f64;
                    cx.spawn(async move |_, cx| {
                        for _ in 0..steps {
                            cx.background_executor()
                                .timer(Duration::from_millis(20))
                                .await;
                            theme::dispatch_ui_test_scroll_wheel(sx, sy, win_h, delta_y);
                        }
                    })
                    .detach();
                    driver.advance();
                }
                TestStep::AssertFontDrawerScroll {
                    min_font_scroll_y,
                    max_font_scroll_y,
                    min_inspector_scroll_y,
                    max_inspector_scroll_y,
                } => {
                    let font_scroll_y = -f32::from(self.inspector_ui.font_drawer_scroll.offset().y);
                    let insp_scroll_y = -f32::from(self.inspector_scroll.offset().y);
                    eprintln!(
                        "[ui-test] assert_font_drawer_scroll: node={:?} font_scroll_y={:.1} insp_scroll_y={:.1}",
                        self.client.selected_node_id,
                        font_scroll_y,
                        insp_scroll_y,
                    );
                    let mut failures = Vec::new();
                    if let Some(min_f) = min_font_scroll_y
                        && font_scroll_y < min_f
                    {
                        failures.push(format!(
                            "font_scroll_y expected >= {min_f:.1}, got {font_scroll_y:.1}"
                        ));
                    }
                    if let Some(max_f) = max_font_scroll_y
                        && font_scroll_y > max_f
                    {
                        failures.push(format!(
                            "font_scroll_y expected <= {max_f:.1}, got {font_scroll_y:.1}"
                        ));
                    }
                    if let Some(min_i) = min_inspector_scroll_y
                        && insp_scroll_y < min_i
                    {
                        failures.push(format!(
                            "inspector_scroll_y expected >= {min_i:.1}, got {insp_scroll_y:.1}"
                        ));
                    }
                    if let Some(max_i) = max_inspector_scroll_y
                        && insp_scroll_y > max_i
                    {
                        failures.push(format!(
                            "inspector_scroll_y expected <= {max_i:.1}, got {insp_scroll_y:.1}"
                        ));
                    }
                    if !failures.is_empty() {
                        eprintln!("[ui-test] ASSERTION FAILED: {}", failures.join("; "));
                        std::process::exit(1);
                    }
                    driver.advance();
                }
                TestStep::ScrollInspector { offset_y } => {
                    // GPUI ScrollHandle uses negative y offset to scroll down.
                    self.inspector_scroll.set_offset(point(px(0.0), px(-offset_y)));
                    driver.advance();
                }
                TestStep::MotionSelectKeyframe { index } => {
                    if let Some(selected) = self.client.selected_node() {
                        let edit_id = editable_node_id(selected).to_string();
                        let ui_id = selected.id.clone();
                        self.inspector_ui.set_selected_keyframe(&ui_id, index);
                        self.inspector_ui.set_selected_keyframe(&edit_id, index);
                    }
                    driver.advance();
                }
                TestStep::MotionAddKeyframe => {
                    let keyframes = self.selected_motion_keyframes();
                    let selected = self
                        .client
                        .selected_node()
                        .map(|n| self.inspector_ui.selected_keyframe(&n.id, keyframes.len()))
                        .unwrap_or(0);
                    if let Some((next, next_selected)) =
                        insert_keyframe_at_midpoint(&keyframes, selected)
                    {
                        self.update_selected_node_keyframes(next, Some(next_selected));
                    }
                    driver.advance();
                }
                TestStep::MotionRemoveKeyframe => {
                    let keyframes = self.selected_motion_keyframes();
                    let selected = self
                        .client
                        .selected_node()
                        .map(|n| self.inspector_ui.selected_keyframe(&n.id, keyframes.len()))
                        .unwrap_or(0);
                    if let Some((next, next_selected)) =
                        remove_keyframe_at(&keyframes, selected)
                    {
                        self.update_selected_node_keyframes(next, Some(next_selected));
                    }
                    driver.advance();
                }
                TestStep::MotionConvertCustom => {
                    if let Some(selected) = self.client.selected_node() {
                        let edit_id = editable_node_id(selected).to_string();
                        let props = self.client.effective_props(selected);
                        let spec = AnimationSpec::from_resolved_props(&props);
                        let ops = inspector::motion_custom_conversion_ops(
                            &edit_id,
                            spec.as_ref(),
                            selected.props.iter().any(|p| p.name == "duration"),
                            selected.props.iter().any(|p| p.name == "loop"),
                        );
                        self.inspector_ui.set_selected_keyframe(&selected.id, 0);
                        self.inspector_ui.set_selected_keyframe(&edit_id, 0);
                        self.send_commit_ops(ops);
                    }
                    driver.advance();
                }
                TestStep::MotionSetCurve { x1, y1, x2, y2 } => {
                    if let Some(selected) = self.client.selected_node() {
                        let edit_id = editable_node_id(selected).to_string();
                        if let Some(curve) = CubicBezier::new(x1, y1, x2, y2) {
                            let encoded = curve.encode();
                            self.client.set_live_node_override(
                                &edit_id,
                                "easing",
                                ResolvedPropValue::String {
                                    value: encoded.clone(),
                                },
                            );
                            if let Some(patch) = self.client.take_throttled_preview_patch() {
                                self.backend.send(patch);
                            }
                            self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                                node_id: edit_id,
                                prop: "easing".to_string(),
                                value: LiteralValue::Str(encoded),
                            }]);
                        }
                    }
                    driver.advance();
                }
                TestStep::MotionTogglePause => {
                    if self.animation_paused {
                        self.resume_animation();
                    } else {
                        self.pause_animation();
                    }
                    driver.advance();
                }
                TestStep::MotionReplay => {
                    if let Some(node_id) = self.client.selected_node_id.clone() {
                        self.replay_node_animation(&node_id);
                    }
                    driver.advance();
                }
                TestStep::OpenContextMenu { node_id } => {
                    let pos = self
                        .bounds_reg
                        .borrow()
                        .nodes
                        .get(&node_id)
                        .map(|g| {
                            point(
                                g.bounds.origin.x + g.bounds.size.width * 0.5,
                                g.bounds.origin.y + g.bounds.size.height * 0.5,
                            )
                        })
                        .unwrap_or_else(|| point(px(420.0), px(360.0)));
                    self.context_menu = Some(ContextMenuState {
                        node_id,
                        position: pos,
                    });
                    driver.advance();
                }
                TestStep::CloseContextMenu => {
                    self.context_menu = None;
                    driver.advance();
                }
                TestStep::SetChatPresentation { presentation } => {
                    if self.client.chat_presentation != presentation {
                        if presentation == InspectorPresentation::SidePanel {
                            self.open_chat_docked();
                        } else {
                            self.client.chat_presentation = presentation;
                            if presentation == InspectorPresentation::Popover
                                && self.client.right_dock_tab == RightDockTab::Chat
                            {
                                self.client.right_dock_tab = RightDockTab::Edit;
                            }
                        }
                        self.chat_popover_offset = (0.0, 0.0);
                    }
                    driver.advance();
                }
                TestStep::SetRightDockTab { tab } => {
                    self.set_right_dock_tab(tab);
                    driver.advance();
                }
                TestStep::ScrollChat { offset_y } => {
                    self.chat_scroll.set_offset(point(px(0.0), px(-offset_y)));
                    driver.advance();
                }
                TestStep::SetAiSettingsOpen { open } => {
                    if !open {
                        self.flush_pending_ai_settings_save(cx);
                        self.clear_api_key_draft_input(cx);
                    }
                    self.client.ai_settings_open = open;
                    if open {
                        if self.client.chat_presentation == InspectorPresentation::SidePanel {
                            self.open_chat_docked();
                        }
                        self.client.right_dock_tab = RightDockTab::Chat;
                        self.ai_config_draft = self.client.ai_config.clone();
                        self.pending_secret_update = SecretUpdate::Unchanged;
                        self.clear_api_key_draft_input(cx);
                        self.push_ai_draft_to_inputs(cx);
                    }
                    driver.advance();
                }
                TestStep::OpenComponentTab { name } => {
                    self.open_workspace_tab(
                        refinel_server::EditTarget::Component { name },
                        cx,
                    );
                    driver.advance();
                }
                TestStep::OpenScreenTab { name } => {
                    self.open_workspace_tab(
                        refinel_server::EditTarget::Screen { name },
                        cx,
                    );
                    driver.advance();
                }
                TestStep::SwitchTab { index } => {
                    self.switch_workspace_tab(index, cx);
                    driver.advance();
                }
                TestStep::CloseTab { index } => {
                    self.close_workspace_tab(index, cx);
                    driver.advance();
                }
                TestStep::ToggleWorkspacePicker { open } => {
                    let kind = if open {
                        LeftDrawerKind::Components
                    } else {
                        LeftDrawerKind::None
                    };
                    self.set_left_drawer(kind, Some(window), cx);
                    driver.advance();
                }
                TestStep::SetLeftDrawer { drawer } => {
                    self.set_left_drawer(drawer, Some(window), cx);
                    driver.advance();
                }
                TestStep::SetLeftDrawerPinned { pinned } => {
                    self.client.left_drawer_pinned = pinned;
                    driver.advance();
                }
                TestStep::HoverPreviewTarget { kind, name } => {
                    let target = if kind == "component" {
                        refinel_server::EditTarget::Component { name }
                    } else {
                        refinel_server::EditTarget::Screen { name }
                    };
                    self.hover_left_drawer_target(Some(target), cx);
                    driver.advance();
                }
                TestStep::ClearHoverPreview => {
                    self.hover_left_drawer_target(None, cx);
                    driver.advance();
                }
                TestStep::ConfirmDrawerTarget { kind, name } => {
                    let target = if kind == "component" {
                        refinel_server::EditTarget::Component { name }
                    } else {
                        refinel_server::EditTarget::Screen { name }
                    };
                    self.confirm_left_drawer_target(target, Some(window), cx);
                    driver.advance();
                }
                TestStep::CreateComponent { name } => {
                    self.create_new_component_tab(name, cx);
                    driver.advance();
                }
                TestStep::SetInputText {
                    target,
                    text,
                    focus,
                } => {
                    let entity = match target.as_str() {
                        "chat" => Some(self.chat_input.clone()),
                        "node_ai" => Some(self.node_ai_input.clone()),
                        "cli_command" => Some(self.ai_cli_cmd_input.clone()),
                        "cli_resume" => Some(self.ai_cli_resume_input.clone()),
                        "ai_model" => Some(self.ai_model_input.clone()),
                        "ai_api_key" => Some(self.ai_api_key_input.clone()),
                        "ai_base_url" => Some(self.ai_base_url_input.clone()),
                        "style_search" => Some(self.style_search_input.clone()),
                        "drawer_search" => Some(self.left_drawer_search_input.clone()),
                        "new_component" => Some(self.new_component_input.clone()),
                        "trigger_target_search" => {
                            Some(self.trigger_target_search_input.clone())
                        }
                        "viewport_width" => Some(self.viewport_width_input.clone()),
                        "viewport_height" => Some(self.viewport_height_input.clone()),
                        "inline" => self.inline_text_edit.as_ref().map(|edit| edit.input.clone()),
                        other if other.starts_with("tf:") => {
                            self.canvas_text_inputs.get(other).cloned()
                        }
                        other if other.starts_with("icon_search:") => {
                            self.inspector_inputs.get(other).cloned()
                        }
                        other => self.inspector_inputs.get(other).cloned(),
                    };
                    if target.starts_with("icon_search:") && entity.is_none() {
                        self.icon_search_draft = text.clone();
                        self.icon_search_query = text.trim().to_string();
                        self.icon_search_input.update(cx, |inp, cx| inp.set_text(text.clone(), cx));
                        if let Some(node) = self.client.selected_node() {
                            self.inspector_ui.icon_menu_open_key = Some(format!("{}:icon", node.id));
                        }
                        driver.advance();
                        return;
                    }
                    if let Some(entity) = entity {
                        if focus {
                            let handle = entity.read(cx).focus_handle(cx);
                            window.focus(&handle);
                        }
                        entity.update(cx, |inp, cx| {
                            inp.set_user_text(text, cx);
                        });
                    } else {
                        eprintln!("[ui-test] input target '{target}' not found");
                    }
                    driver.advance();
                }
                TestStep::SendChat { prompt } => {
                    self.submit_chat_prompt(prompt, cx);
                    driver.advance();
                }
                TestStep::WaitChatIdle { timeout_ms } => {
                    let idle = !self.client.chat_busy;
                    driver.poll_wait_condition(idle, timeout_ms, "chat_idle");
                }
                TestStep::WaitSettled {
                    min_frames,
                    extra_ms,
                } => {
                    driver.poll_wait_settled(self.motion.should_repaint(), min_frames, extra_ms);
                }
                TestStep::WaitVariants { active, timeout_ms } => {
                    let ok = self.client.is_comparing_variants() == active;
                    driver.poll_wait_condition(ok, timeout_ms, "variants");
                }
                TestStep::CaptureSck {
                    capture_bin,
                    out_path,
                } => {
                    driver.poll_capture(capture_bin, out_path);
                }
                TestStep::SignalAndWait {
                    ready_file,
                    continue_file,
                    timeout_ms,
                } => {
                    driver.poll_signal_and_wait(&ready_file, &continue_file, timeout_ms);
                }
                TestStep::Exit => {
                    driver.advance();
                    window.remove_window();
                    cx.quit();
                }
            }
        }
        self.ui_test = Some(driver);
    }

}
