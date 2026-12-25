use super::*;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ContextMenuLayout {
    pub x: f32,
    pub y: f32,
    pub menu_w: f32,
    pub component_to_edit: Option<String>,
    pub can_decompose: bool,
    pub can_delete: bool,
}

impl ContextMenuLayout {
    pub(super) fn decompose_offset_y(&self) -> f32 {
        if self.component_to_edit.is_some() {
            110.0
        } else {
            78.0
        }
    }

    pub(super) fn delete_offset_y(&self) -> f32 {
        self.decompose_offset_y() + if self.can_decompose { 32.0 } else { 0.0 }
    }
}

impl StudioView {
    pub(super) fn sync_text_inputs(
        &mut self,
        theme: &ResolvedTheme,
        preview_theme: &ResolvedTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // 1) Sync chat/chrome input styling only when theme or drawer kind changes
        let chrome_key = (theme.is_dark, self.client.left_drawer);
        if self.last_synced_chrome_key != Some(chrome_key) {
            self.last_synced_chrome_key = Some(chrome_key);
            let chat_style = TextInputStyle {
                font_family: ui_font_family(),
                font_weight: FontWeight::NORMAL,
                font_size: 12.0,
                text_color: theme.text_primary,
                placeholder_color: theme.text_tertiary,
                selection_bg: theme.accent.opacity(0.28),
                caret_color: theme.accent,
                bg_color: None,
                radius: 8.0,
                pad_x: 9.0,
                pad_y: 5.5,
                align: TextHorizontalAlign::Leading,
                masked: false,
                multiline: true,
                enter_inserts_newline: false,
                max_lines: 5,
                line_height: None,
                intrinsic_content_width: None,
                ..TextInputStyle::default()
            };
            self.chat_input.update(cx, |inp, _| {
                inp.update_style_and_placeholder(
                    "画面全体のデザイン変更を依頼",
                    chat_style.clone(),
                );
            });

            let mut node_ai_style = chat_style.clone();
            node_ai_style.max_lines = 3;
            self.node_ai_input.update(cx, |inp, _| {
                inp.update_style_and_placeholder("この要素をAIで調整", node_ai_style);
            });
            let mut search_style = chat_style;
            search_style.font_size = 12.0;
            search_style.pad_x = 2.0;
            search_style.pad_y = 3.5;
            search_style.radius = 7.0;
            search_style.multiline = false;
            search_style.max_lines = 1;
            self.icon_search_input.update(cx, |inp, _| {
                inp.update_style_and_placeholder("アイコンを検索", search_style.clone());
            });
            self.style_search_input.update(cx, |inp, _| {
                inp.update_style_and_placeholder("スタイルを検索", search_style.clone());
            });
            self.trigger_target_search_input.update(cx, |inp, _| {
                inp.update_style_and_placeholder("ターゲットを検索", search_style.clone());
            });
            let drawer_placeholder = match self.client.left_drawer {
                LeftDrawerKind::Components => "部品名や文字で検索",
                _ => "画面名や文字で検索",
            };
            self.left_drawer_search_input.update(cx, |inp, _| {
                inp.update_style_and_placeholder(drawer_placeholder, search_style.clone());
            });
            self.new_component_input.update(cx, |inp, _| {
                inp.update_style_and_placeholder("Card", search_style);
            });
        }

        if self.client.ai_settings_open || self.last_synced_ai_theme_dark != Some(theme.is_dark) {
            self.last_synced_ai_theme_dark = Some(theme.is_dark);
            let ai_mono_style = TextInputStyle {
                font_family: self.fonts.mono(),
                font_weight: FontWeight::NORMAL,
                font_size: 11.5,
                text_color: theme.text_primary,
                placeholder_color: theme.text_tertiary,
                selection_bg: theme.accent.opacity(0.28),
                caret_color: theme.accent,
                bg_color: None,
                radius: 8.0,
                pad_x: 9.0,
                pad_y: 5.0,
                align: TextHorizontalAlign::Leading,
                masked: false,
                multiline: false,
                enter_inserts_newline: false,
                max_lines: 1,
                line_height: None,
                intrinsic_content_width: None,
                ..TextInputStyle::default()
            };
            let mut ai_key_style = ai_mono_style.clone();
            ai_key_style.masked = !self.ai_key_visible;

            let cmd_focused = self
                .ai_cli_cmd_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let cmd_val = self.ai_config_draft.cli_command.clone();
            self.ai_cli_cmd_input.update(cx, |inp, _| {
                inp.sync_external(
                    &cmd_val,
                    "claude -p ...",
                    ai_mono_style.clone(),
                    cmd_focused,
                );
            });

            let res_focused = self
                .ai_cli_resume_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let res_val = self.ai_config_draft.cli_resume_command.clone();
            self.ai_cli_resume_input.update(cx, |inp, _| {
                inp.sync_external(&res_val, "任意", ai_mono_style.clone(), res_focused);
            });

            let model_focused = self
                .ai_model_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let model_val = self.ai_config_draft.active_model().to_string();
            let model_ph = if self.ai_config_draft.backend == AiBackendKind::CustomCli {
                "既定"
            } else {
                "モデル名を入力または検索"
            };
            self.ai_model_input.update(cx, |inp, _| {
                inp.sync_external(&model_val, model_ph, ai_mono_style.clone(), model_focused);
            });

            let key_focused = self
                .ai_api_key_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let key_val = self.ai_api_key_draft.clone();
            let key_ph = chat_panel::api_key_placeholder(&self.ai_config_draft);
            self.ai_api_key_input.update(cx, |inp, _| {
                inp.sync_external(&key_val, key_ph, ai_key_style, key_focused);
            });

            let url_focused = self
                .ai_base_url_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            let url_val = self.ai_config_draft.api_base_url.clone();
            self.ai_base_url_input.update(cx, |inp, _| {
                inp.sync_external(&url_val, "https://.../v1", ai_mono_style, url_focused);
            });
        }

        // 1b) Sync responsive viewport dimension inputs
        let (vp_w, vp_h) = self
            .client
            .viewport
            .active_size()
            .unwrap_or(self.viewport_last_responsive_size);
        let vp_w_focused = self
            .viewport_width_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let vp_h_focused = self
            .viewport_height_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let vp_key = (theme.is_dark, vp_w, vp_h);
        if self.last_synced_viewport_dims != Some(vp_key) || vp_w_focused || vp_h_focused {
            self.last_synced_viewport_dims = Some(vp_key);
            let vp_dim_style = TextInputStyle {
                font_family: self.fonts.mono(),
                font_weight: FontWeight::MEDIUM,
                font_size: 11.5,
                text_color: theme.text_primary,
                placeholder_color: theme.text_tertiary,
                selection_bg: theme.accent.opacity(0.28),
                caret_color: theme.accent,
                bg_color: None,
                radius: 7.0,
                pad_x: 4.0,
                pad_y: 3.5,
                align: TextHorizontalAlign::Center,
                masked: false,
                multiline: false,
                enter_inserts_newline: false,
                max_lines: 1,
                line_height: None,
                intrinsic_content_width: None,
                ..TextInputStyle::default()
            };
            let vp_w_str = vp_w.to_string();
            self.viewport_width_input.update(cx, |inp, _| {
                inp.sync_external(&vp_w_str, "幅", vp_dim_style.clone(), vp_w_focused);
            });
            let vp_h_str = vp_h.to_string();
            self.viewport_height_input.update(cx, |inp, _| {
                inp.sync_external(&vp_h_str, "高さ", vp_dim_style, vp_h_focused);
            });
        }

        // 2) Sync canvas `text-field` inputs (main screen + active comparison variants)
        let mut specs = Vec::new();
        if let Some(ref snap) = self.client.snapshot {
            canvas_view::collect_text_field_specs(
                &snap.tree,
                "main",
                &self.client,
                preview_theme,
                &self.fonts,
                true,
                &mut specs,
            );
        }
        if self.client.is_comparing_variants() {
            for variant in &self.client.variants {
                let scope = format!("variant:{}", variant.id);
                canvas_view::collect_text_field_specs(
                    &variant.snapshot.tree,
                    &scope,
                    &self.client,
                    preview_theme,
                    &self.fonts,
                    false,
                    &mut specs,
                );
            }
        }

        let mut focused_input_node: Option<String> = None;
        for mut spec in specs {
            if spec.is_password {
                spec.style.masked = !self.revealed_passwords.contains(&spec.node_id);
            }
            let key = spec.key;
            let spec_node_id = spec.node_id.clone();
            let variant_id = key
                .strip_prefix("tf:variant:")
                .and_then(|rest| rest.split(':').next())
                .map(ToOwned::to_owned);
            self.canvas_input_meta.insert(
                key.clone(),
                CanvasTextInputMeta {
                    state_name: spec.state_name,
                    source_id: spec.source_id,
                    on_submit: spec.on_submit,
                    on_change: spec.on_change,
                    variant_id: variant_id.clone(),
                },
            );

            if let Some(entity) = self.canvas_text_inputs.get(&key) {
                let is_focused = entity.read(cx).focus_handle(cx).is_focused(window);
                if is_focused && variant_id.is_none() {
                    focused_input_node = Some(spec_node_id);
                }
                entity.update(cx, |inp, _| {
                    inp.sync_external(
                        &spec.external_value,
                        &spec.placeholder,
                        spec.style,
                        is_focused,
                    );
                });
            } else {
                let init_val = spec.external_value.clone();
                let placeholder = spec.placeholder.clone();
                let style = spec.style;
                let entity = cx.new(|cx| StudioTextInput::new(cx, init_val, placeholder, style));
                let key_for_sub = key.clone();
                let sub = cx.subscribe(&entity, move |this, _e, ev: &TextInputEvent, _cx| {
                    let Some(meta) = this.canvas_input_meta.get(&key_for_sub).cloned() else {
                        return;
                    };
                    match ev {
                        TextInputEvent::Changed(next_text) => {
                            if let Some(name) = meta.state_name {
                                if let Some(vid) = meta.variant_id.clone() {
                                    this.backend.send(ClientMessage::SetVariantState {
                                        variant_id: vid,
                                        name,
                                        value: RuntimeValue::Str(next_text.clone()),
                                    });
                                } else {
                                    this.backend.send(ClientMessage::SetState {
                                        name,
                                        value: RuntimeValue::Str(next_text.clone()),
                                    });
                                }
                            }
                            let allow_change =
                                meta.variant_id.is_some() || !this.client.is_edit_mode();
                            if allow_change && let Some((action, args)) = meta.on_change.clone() {
                                if let Some(vid) = meta.variant_id.clone() {
                                    this.backend.send(ClientMessage::InvokeVariantAction {
                                        variant_id: vid,
                                        action,
                                        args,
                                    });
                                } else {
                                    this.backend
                                        .send(ClientMessage::InvokeAction { action, args });
                                }
                            }
                        }
                        TextInputEvent::Submitted(_) => {
                            let allow_submit =
                                meta.variant_id.is_some() || !this.client.is_edit_mode();
                            if allow_submit {
                                let has_submit_trigger = meta.variant_id.is_none()
                                    && this.client.has_animation_trigger("submit", &meta.source_id);
                                if let Some((action, args)) = meta.on_submit.clone() {
                                    if let Some(vid) = meta.variant_id.clone() {
                                        this.backend.send(ClientMessage::InvokeVariantAction {
                                            variant_id: vid,
                                            action,
                                            args,
                                        });
                                    } else {
                                        this.backend
                                            .send(ClientMessage::InvokeAction { action, args });
                                    }
                                }
                                if has_submit_trigger {
                                    this.backend.send(ClientMessage::InvokeEvent {
                                        event: "submit".to_string(),
                                        source_id: meta.source_id.clone(),
                                    });
                                }
                            }
                        }
                        TextInputEvent::Blurred(_) => {}
                    }
                });
                self.canvas_text_inputs.insert(key.clone(), entity);
                self.canvas_input_subs.insert(key, sub);
            }
        }
        if !self.client.is_edit_mode()
            && !self.client.is_comparing_variants()
            && self.bounds_reg.borrow().has_focus_tracking()
            && focused_input_node.is_some()
            && self.runtime_interaction.focused != focused_input_node
        {
            self.runtime_interaction.focused = focused_input_node;
            self.sync_runtime_interaction_state();
        }

        // Keep the active on-canvas text editor's appearance aligned with theme/prop updates.
        if let Some((node_id, input)) = self
            .inline_text_edit
            .as_ref()
            .map(|edit| (edit.node_id.clone(), edit.input.clone()))
            && let Some(node) = self
                .client
                .snapshot
                .as_ref()
                .and_then(|snap| snap.tree.find_by_id(&node_id))
                .cloned()
            && let Some(style) =
                canvas_view::inline_text_edit_style(&node, &self.client, preview_theme, &self.fonts)
        {
            input.update(cx, |inp, _| {
                inp.update_style_and_placeholder("", style);
            });
        }

        // 3) Sync Inspector inputs for the currently selected node
        let insp_specs = inspector::collect_inspector_input_specs(
            &self.client,
            &self.inspector_ui,
            preview_theme.is_dark,
        );
        for spec in insp_specs {
            let is_tok_name = spec.key.starts_with("tok_name:");
            let style = TextInputStyle {
                font_family: if spec.monospace {
                    self.fonts.mono()
                } else {
                    ui_font_family()
                },
                font_weight: if is_tok_name {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                },
                font_size: if spec.monospace {
                    11.5
                } else if is_tok_name {
                    12.5
                } else {
                    12.0
                },
                text_color: theme.text_primary,
                placeholder_color: theme.text_tertiary,
                selection_bg: theme.accent.opacity(0.28),
                caret_color: theme.accent,
                bg_color: None,
                radius: 7.0,
                pad_x: if spec.align_right {
                    2.0
                } else if spec.key.starts_with("font_custom:") {
                    6.0
                } else if spec.key.starts_with("icon_search:") || is_tok_name {
                    0.0
                } else {
                    9.0
                },
                pad_y: if spec.multiline { 5.5 } else { 4.0 },
                align: if spec.align_right {
                    TextHorizontalAlign::Trailing
                } else {
                    TextHorizontalAlign::Leading
                },
                masked: false,
                multiline: spec.multiline,
                enter_inserts_newline: false,
                max_lines: spec.max_lines,
                line_height: None,
                intrinsic_content_width: None,
                ..TextInputStyle::default()
            };

            let key = spec.key;
            if let Some(entity) = self.inspector_inputs.get(&key) {
                let is_focused = entity.read(cx).focus_handle(cx).is_focused(window);
                if spec.sync_from_external {
                    entity.update(cx, |inp, _| {
                        inp.sync_external(
                            &spec.initial_value,
                            &spec.placeholder,
                            style,
                            is_focused,
                        );
                    });
                    if !is_focused {
                        self.inspector_drafts
                            .insert(key.clone(), spec.initial_value);
                    }
                } else {
                    entity.update(cx, |inp, _| {
                        inp.update_style_and_placeholder(&spec.placeholder, style);
                    });
                }
            } else {
                self.inspector_drafts
                    .insert(key.clone(), spec.initial_value.clone());
                let entity = cx.new(|cx| {
                    StudioTextInput::new(cx, spec.initial_value, spec.placeholder, style)
                });
                let key_for_sub = key.clone();
                let sub = cx.subscribe(&entity, move |this, _e, ev: &TextInputEvent, cx| {
                    this.handle_inspector_input_event(&key_for_sub, ev, cx);
                });
                self.inspector_inputs.insert(key.clone(), entity);
                self.inspector_input_subs.insert(key, sub);
            }
        }
    }

    fn padding_handle_prop(client: &StudioClientState, node_id: &str) -> &'static str {
        let Some(node) = client
            .snapshot
            .as_ref()
            .and_then(|snap| snap.tree.find_by_id(node_id))
        else {
            return "padding";
        };
        if node.props.iter().any(|p| p.name == "padding-right")
            || client
                .live_node_prop_override(&node.id, node.source_id.as_deref(), "padding-right")
                .is_some()
        {
            "padding-right"
        } else if node.props.iter().any(|p| p.name == "padding-x")
            || client
                .live_node_prop_override(&node.id, node.source_id.as_deref(), "padding-x")
                .is_some()
        {
            "padding-x"
        } else {
            "padding"
        }
    }

    pub(super) fn is_redundant_literal_string(&self, node_id: &str, prop: &str, val: &str) -> bool {
        match self.client.committed_node_prop(node_id, prop) {
            Some(existing) => {
                matches!(existing.provenance, PropProvenance::Literal { .. })
                    && matches!(&existing.value, ResolvedPropValue::String { value } if value == val)
            }
            None => val.is_empty(),
        }
    }

    pub(super) fn is_redundant_literal_number(
        &self,
        node_id: &str,
        prop: &str,
        clamped: f64,
    ) -> bool {
        match self.client.committed_node_prop(node_id, prop) {
            Some(existing) => {
                matches!(existing.provenance, PropProvenance::Literal { .. })
                    && matches!(existing.value, ResolvedPropValue::Number { value } if (value - clamped).abs() < 1e-6)
            }
            None => false,
        }
    }

    pub(super) fn is_redundant_literal_percent(
        &self,
        node_id: &str,
        prop: &str,
        clamped: f64,
    ) -> bool {
        match self.client.committed_node_prop(node_id, prop) {
            Some(existing) => {
                matches!(existing.provenance, PropProvenance::Literal { .. })
                    && matches!(existing.value, ResolvedPropValue::Percent { value } if (value - clamped).abs() < 1e-6)
            }
            None => false,
        }
    }

    pub(super) fn prop_input_is_percent(&self, node_id: &str, prop: &str) -> bool {
        if let Some(style_name) = node_id.strip_prefix("@style/") {
            if let Some(existing) = self
                .client
                .live_style_overrides
                .get(style_name)
                .and_then(|props| props.get(prop))
            {
                return matches!(existing, ResolvedPropValue::Percent { .. });
            }
            let styles = self.client.parsed_styles();
            return styles
                .iter()
                .find(|style| style.name == style_name)
                .and_then(|style| style.props.iter().find(|p| p.name == prop))
                .is_some_and(|p| {
                    matches!(
                        p.value,
                        refinel_core::ast::PropValue::Literal(
                            refinel_core::ast::LiteralValue::Percent(_)
                        )
                    )
                });
        }
        let edit_id = self.client.resolve_editable_node_id(node_id);
        if self
            .client
            .live_node_prop_override(&edit_id, None, prop)
            .is_some_and(|value| matches!(value, ResolvedPropValue::Percent { .. }))
        {
            return true;
        }
        self.client
            .committed_node_prop(&edit_id, prop)
            .is_some_and(|p| matches!(p.value, ResolvedPropValue::Percent { .. }))
    }

    pub(super) fn is_redundant_keyframes(&self, edit_id: &str, encoded: &str) -> bool {
        self.client
            .committed_node_prop(edit_id, "keyframes")
            .is_some_and(|existing| {
                matches!(&existing.value, ResolvedPropValue::String { value } if value == encoded)
            })
    }

    /// Applies a keyframe text field edit to the node's current timeline and returns
    /// `(editable_node_id, encoded_keyframes)` when the input is a valid number.
    pub(super) fn edited_keyframes_for_input(
        &self,
        nid: &str,
        index: usize,
        channel: KeyframeChannel,
        raw: &str,
    ) -> Option<(String, String)> {
        let value = raw.trim().parse::<f64>().ok()?;
        if !value.is_finite() {
            return None;
        }
        let edit_id = self.client.resolve_editable_node_id(nid);
        let mut keyframes = self
            .current_motion_keyframes_for_node(&edit_id)
            .unwrap_or_else(default_custom_keyframes);
        if index >= keyframes.len() {
            return None;
        }
        update_keyframe_channel(&mut keyframes, index, channel, value);
        Some((edit_id, format_keyframes(&keyframes)))
    }

    pub(super) fn parse_clamped_inspector_number(
        prop: &str,
        raw: &str,
        percent_mode: bool,
    ) -> Option<(f64, LiteralValue)> {
        if prop == "aspect-ratio" {
            return parse_aspect_ratio_input(raw);
        }
        let trimmed = raw.trim();
        let (body, explicit_percent) = match trimmed.strip_suffix('%') {
            Some(rest) => (rest.trim(), true),
            None => (trimmed, false),
        };
        if body.is_empty() || body == "-" || body == "." || body == "-." || body.ends_with('.') {
            return None;
        }
        let parsed = body.parse::<f64>().ok()?;
        if !parsed.is_finite() {
            return None;
        }
        if prop == "opacity" {
            let pct = parsed.clamp(0.0, 100.0);
            let frac = (pct.round() / 100.0).clamp(0.0, 1.0);
            let lit = if (frac - frac.round()).abs() < 1e-6 {
                LiteralValue::Int(frac.round() as i64)
            } else {
                LiteralValue::Float(frac)
            };
            return Some((frac, lit));
        }
        if prop == "scale" {
            let pct = parsed.clamp(10.0, 300.0);
            let factor = (pct.round() / 100.0).clamp(0.1, 3.0);
            let lit = if (factor - factor.round()).abs() < 1e-6 {
                LiteralValue::Int(factor.round() as i64)
            } else {
                LiteralValue::Float(factor)
            };
            return Some((factor, lit));
        }
        let supports_percent = matches!(
            prop,
            "width"
                | "height"
                | "min-width"
                | "max-width"
                | "min-height"
                | "max-height"
                | "line-height"
        );
        let is_percent = explicit_percent || (percent_mode && supports_percent);
        if is_percent {
            if !supports_percent {
                return None;
            }
            let (p_lo, p_hi) = match prop {
                "line-height" => (10.0, 500.0),
                _ => (0.0, 100.0),
            };
            let clamped = parsed.clamp(p_lo, p_hi);
            return Some((clamped, LiteralValue::Percent(clamped)));
        }
        let (lo, hi) = match prop {
            "columns" => (1.0, 12.0),
            "size" => (1.0, 240.0),
            "line-height" => (1.0, 300.0),
            "letter-spacing" => (-20.0, 100.0),
            "max-lines" => (1.0, 100.0),
            "rotate" => (-180.0, 180.0),
            "backdrop-blur" => (0.0, 48.0),
            "blur" => (0.0, 32.0),
            "thickness" => (0.5, 32.0),
            "rows" => (1.0, 24.0),
            "step" => (0.01, 1000.0),
            "min" | "max" => (-100000.0, 100000.0),
            "duration" => (50.0, 5000.0),
            "delay" => (0.0, 3000.0),
            "shadow" => (0.0, 100.0),
            "z-index" => (-1000.0, 1000.0),
            _ => (0.0, 1200.0),
        };
        let clamped = if matches!(prop, "max-lines" | "z-index") {
            parsed.round().clamp(lo, hi)
        } else {
            parsed.clamp(lo, hi)
        };
        let lit = if prop == "columns"
            || prop == "rows"
            || prop == "max-lines"
            || prop == "z-index"
            || (clamped - clamped.round()).abs() < 1e-6
        {
            LiteralValue::Int(clamped.round() as i64)
        } else {
            LiteralValue::Float(clamped)
        };
        Some((clamped, lit))
    }

    pub(super) fn current_gradient_for_node(
        &self,
        node_id: &str,
        prop: &str,
    ) -> Option<(Option<f64>, Vec<refinel_core::ResolvedGradientStop>)> {
        if let Some(val) = self.client.live_node_prop_override(node_id, None, prop) {
            match val {
                ResolvedPropValue::LinearGradient { angle, stops } => {
                    return Some((Some(*angle), stops.clone()));
                }
                ResolvedPropValue::RadialGradient { stops } => {
                    return Some((None, stops.clone()));
                }
                _ => {}
            }
        }
        if let Some(p) = self.client.committed_node_prop(node_id, prop) {
            match &p.value {
                ResolvedPropValue::LinearGradient { angle, stops } => {
                    return Some((Some(*angle), stops.clone()));
                }
                ResolvedPropValue::RadialGradient { stops } => {
                    return Some((None, stops.clone()));
                }
                _ => {}
            }
        }
        None
    }

    pub(super) fn parse_grad_stop_picker_key(picker_key: &str) -> Option<(String, String, usize)> {
        let rest = picker_key.strip_prefix("grad_stop:")?;
        let (rest, idx_str) = rest.rsplit_once(':')?;
        let (nid, prop) = rest.rsplit_once(':')?;
        let idx = idx_str.parse::<usize>().ok()?;
        Some((nid.to_string(), prop.to_string(), idx))
    }

    fn current_state_viewport_condition(
        &self,
        node_id: &str,
        state_name: &str,
    ) -> Option<ViewportCondition> {
        let edit_id = self.client.resolve_editable_node_id(node_id);
        if let Some(live) = self
            .inspector_ui
            .live_state_bp
            .get(&(edit_id.clone(), state_name.to_string()))
            .copied()
        {
            return Some(live);
        }
        if let Some(pending) = &self.inspector_ui.pending_responsive_state
            && pending.matches(&edit_id, state_name)
        {
            return Some(pending.condition);
        }
        let node = self.client.selected_node()?;
        if editable_node_id(node) != edit_id {
            return None;
        }
        let state = node.states.iter().find(|s| s.name == state_name)?;
        ViewportCondition::parse(&state.condition_source)
    }

    fn apply_viewport_slot(cond: ViewportCondition, slot: &str, width: f64) -> ViewportCondition {
        let w = clamp_breakpoint(width);
        match (cond, slot) {
            (ViewportCondition::Below { inclusive, .. }, _) => ViewportCondition::Below {
                width: w,
                inclusive,
            },
            (ViewportCondition::AtLeast { exclusive, .. }, _) => ViewportCondition::AtLeast {
                width: w,
                exclusive,
            },
            (
                ViewportCondition::Between {
                    min_exclusive,
                    max,
                    max_inclusive,
                    ..
                },
                "min",
            ) => {
                let lo = w.min(max - 1.0).max(240.0);
                ViewportCondition::Between {
                    min: lo,
                    min_exclusive,
                    max,
                    max_inclusive,
                }
            }
            (
                ViewportCondition::Between {
                    min,
                    min_exclusive,
                    max_inclusive,
                    ..
                },
                "max",
            ) => {
                let hi = w.max(min + 1.0);
                ViewportCondition::Between {
                    min,
                    min_exclusive,
                    max: hi,
                    max_inclusive,
                }
            }
            (other, _) => other,
        }
    }

    fn clamp_constraint_pair(&self, node_id: &str, prop: &str, val: f64, percent: bool) -> f64 {
        if percent {
            return val.clamp(0.0, 100.0);
        }
        let partner = match prop {
            "min-width" => Some(("max-width", true)),
            "max-width" => Some(("min-width", false)),
            "min-height" => Some(("max-height", true)),
            "max-height" => Some(("min-height", false)),
            _ => None,
        };
        let Some((other_prop, is_min)) = partner else {
            return val;
        };
        let edit_id = self.client.resolve_editable_node_id(node_id);
        let other_val = self
            .client
            .live_node_prop_override(&edit_id, None, other_prop)
            .or_else(|| {
                self.client
                    .committed_node_prop(&edit_id, other_prop)
                    .map(|p| &p.value)
            })
            .and_then(|v| match v {
                ResolvedPropValue::Number { value } => Some(*value),
                _ => None,
            });
        match (other_val, is_min) {
            (Some(max_v), true) => val.min(max_v),
            (Some(min_v), false) => val.max(min_v),
            _ => val,
        }
    }

    pub(super) fn apply_live_hex_for_picker_key(&mut self, picker_key: &str, hex: &str) {
        if let Some((nid, prop, stop_idx)) = Self::parse_grad_stop_picker_key(picker_key) {
            let edit_id = self.client.resolve_editable_node_id(&nid);
            if let Some((angle, mut stops)) = self.current_gradient_for_node(&edit_id, &prop)
                && stop_idx < stops.len()
            {
                stops[stop_idx].light = hex.to_string();
                stops[stop_idx].dark = hex.to_string();
                stops[stop_idx].token = None;
                let next_val = match angle {
                    Some(a) => ResolvedPropValue::LinearGradient { angle: a, stops },
                    None => ResolvedPropValue::RadialGradient { stops },
                };
                self.client
                    .set_live_node_override(&edit_id, &prop, next_val);
                self.inspector_ui
                    .sync_color_picker_external(picker_key, hex);
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
            }
            return;
        }
        if let Some(rest) = picker_key
            .strip_prefix("lit_color:")
            .or_else(|| picker_key.strip_prefix("detach_color:"))
            && let Some((nid, prop)) = rest.rsplit_once(':')
        {
            self.client.set_live_node_override(
                nid,
                prop,
                ResolvedPropValue::Color {
                    light: hex.to_string(),
                    dark: hex.to_string(),
                },
            );
            self.inspector_ui
                .sync_color_picker_external(picker_key, hex);
            if let Some(patch) = self.client.take_throttled_preview_patch() {
                self.backend.send(patch);
            }
        } else if let Some((token_name, mode_is_dark)) =
            Self::parse_token_color_picker_key(picker_key)
        {
            let is_dark = mode_is_dark.unwrap_or(self.last_resolved_is_dark);
            let existing = self.client.effective_color_token(&token_name);
            let (light, dark) = if is_dark {
                (
                    existing
                        .as_ref()
                        .map(|p| p.light.clone())
                        .unwrap_or_else(|| hex.to_string()),
                    hex.to_string(),
                )
            } else {
                (
                    hex.to_string(),
                    existing
                        .as_ref()
                        .map(|p| p.dark.clone())
                        .unwrap_or_else(|| hex.to_string()),
                )
            };
            self.client
                .set_live_color_token_override(&token_name, light, dark);
            self.inspector_ui
                .sync_color_picker_external(picker_key, hex);
            if let Some(patch) = self.client.take_throttled_preview_patch() {
                self.backend.send(patch);
            }
        }
    }

    pub(super) fn hex_commit_ops_for_picker_key(
        &self,
        picker_key: &str,
        hex: &str,
    ) -> Option<(Vec<RewriteOp>, bool)> {
        if let Some((nid, prop, stop_idx)) = Self::parse_grad_stop_picker_key(picker_key) {
            let edit_id = self.client.resolve_editable_node_id(&nid);
            if let Some((angle, mut stops)) = self.current_gradient_for_node(&edit_id, &prop)
                && stop_idx < stops.len()
            {
                stops[stop_idx].light = hex.to_string();
                stops[stop_idx].dark = hex.to_string();
                stops[stop_idx].token = None;
                let spec = inspector::gradient_kind_to_prop_value_spec(angle, &stops);
                return Some((
                    vec![RewriteOp::SetNodePropValue {
                        node_id: edit_id,
                        prop,
                        value: spec,
                    }],
                    false,
                ));
            }
            return None;
        }
        if let Some(rest) = picker_key
            .strip_prefix("lit_color:")
            .or_else(|| picker_key.strip_prefix("detach_color:"))
            && let Some((nid, prop)) = rest.rsplit_once(':')
        {
            let redundant = self
                .client
                .committed_node_prop(nid, prop)
                .is_some_and(|existing| {
                    matches!(existing.provenance, PropProvenance::Literal { .. })
                        && match &existing.value {
                            ResolvedPropValue::Color { light, dark } => {
                                light.eq_ignore_ascii_case(hex) && dark.eq_ignore_ascii_case(hex)
                            }
                            ResolvedPropValue::String { value } => value.eq_ignore_ascii_case(hex),
                            _ => false,
                        }
                });
            return Some((
                vec![RewriteOp::SetNodePropLiteral {
                    node_id: self.client.resolve_editable_node_id(nid),
                    prop: prop.to_string(),
                    value: LiteralValue::Str(hex.to_string()),
                }],
                redundant,
            ));
        }
        if let Some((token_name, mode_is_dark)) = Self::parse_token_color_picker_key(picker_key) {
            let is_dark = mode_is_dark.unwrap_or(self.last_resolved_is_dark);
            let redundant = self
                .client
                .committed_color_token(&token_name)
                .is_some_and(|pair| {
                    let current = if is_dark { &pair.dark } else { &pair.light };
                    current.eq_ignore_ascii_case(hex)
                });
            return Some((
                vec![RewriteOp::UpdateColorToken {
                    name: token_name,
                    light: (!is_dark).then(|| hex.to_string()),
                    dark: is_dark.then(|| hex.to_string()),
                }],
                redundant,
            ));
        }
        None
    }

    pub(super) fn parse_token_color_picker_key(picker_key: &str) -> Option<(String, Option<bool>)> {
        let rest = picker_key.strip_prefix("tok_color:")?;
        if let Some(themed) = rest.strip_prefix("theme:") {
            let (mode, token_name) = themed.split_once(':')?;
            if token_name.is_empty() {
                return None;
            }
            return Some((token_name.to_string(), Some(mode == "dark")));
        }
        let parts: Vec<&str> = rest.rsplitn(3, ':').collect();
        if parts.len() == 3 {
            Some((parts[0].to_string(), None))
        } else {
            None
        }
    }

    pub(super) fn parse_theme_token_name_input_key(key: &str) -> Option<TokenCategory> {
        match key {
            "tok_name:color" => Some(TokenCategory::Color),
            "tok_name:space" => Some(TokenCategory::Space),
            "tok_name:radius" => Some(TokenCategory::Radius),
            _ => None,
        }
    }

    pub(super) fn active_theme_token_name(&self, category: TokenCategory) -> Option<String> {
        let tokens = &self.client.snapshot.as_ref()?.tokens;
        let selected = self.inspector_ui.selected_theme_token(category);
        match category {
            TokenCategory::Color => {
                if let Some(sel) = selected {
                    tokens
                        .colors
                        .iter()
                        .find(|t| t.name == sel)
                        .map(|t| t.name.clone())
                } else {
                    tokens.colors.first().map(|t| t.name.clone())
                }
            }
            TokenCategory::Space => {
                if let Some(sel) = selected {
                    tokens
                        .spaces
                        .iter()
                        .find(|t| t.name == sel)
                        .map(|t| t.name.clone())
                } else {
                    tokens.spaces.first().map(|t| t.name.clone())
                }
            }
            TokenCategory::Radius => {
                if let Some(sel) = selected {
                    tokens
                        .radii
                        .iter()
                        .find(|t| t.name == sel)
                        .map(|t| t.name.clone())
                } else {
                    tokens.radii.first().map(|t| t.name.clone())
                }
            }
        }
    }

    pub(super) fn prepare_theme_token_rename(
        &self,
        category: TokenCategory,
        raw_input: &str,
    ) -> Result<Option<(String, String)>, &'static str> {
        let Some(tokens) = self.client.snapshot.as_ref().map(|s| &s.tokens) else {
            return Ok(None);
        };
        let Some(old_name) = self.active_theme_token_name(category) else {
            return Ok(None);
        };
        let Some(candidate) = inspector::sanitize_token_name_input(raw_input) else {
            return Ok(None);
        };
        if candidate == old_name {
            return Ok(None);
        }
        let collides = match category {
            TokenCategory::Color => tokens
                .colors
                .iter()
                .any(|t| t.name != old_name && t.name.eq_ignore_ascii_case(&candidate)),
            TokenCategory::Space => tokens
                .spaces
                .iter()
                .any(|t| t.name != old_name && t.name.eq_ignore_ascii_case(&candidate)),
            TokenCategory::Radius => tokens
                .radii
                .iter()
                .any(|t| t.name != old_name && t.name.eq_ignore_ascii_case(&candidate)),
        };
        if collides {
            return Err("同じ名前の項目がすでにあります");
        }
        Ok(Some((old_name, candidate)))
    }

    pub(super) fn sync_theme_token_name_input(
        &mut self,
        category: TokenCategory,
        raw_name: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let key = format!("tok_name:{}", category.as_str());
        let display = raw_name.unwrap_or_default().to_string();
        self.inspector_drafts.insert(key.clone(), display.clone());
        if let Some(entity) = self.inspector_inputs.get(&key).cloned() {
            entity.update(cx, |inp, cx| inp.set_text(display, cx));
        }
    }

    pub(super) fn add_theme_token(
        &mut self,
        category: TokenCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tokens) = self.client.snapshot.as_ref().map(|s| s.tokens.clone()) else {
            return;
        };
        let input_key = format!("tok_name:{}", category.as_str());
        self.client.cancel_debounced_commit(&input_key);
        let (new_name, op) = match category {
            TokenCategory::Color => {
                let (name, light, dark) = inspector::next_new_color_token(&tokens);
                (
                    name.clone(),
                    RewriteOp::Upsert {
                        spec: refinel_core::UpsertTarget::ColorToken {
                            name,
                            light: Some(light),
                            dark: Some(dark),
                        },
                    },
                )
            }
            TokenCategory::Space | TokenCategory::Radius => {
                let (name, value) = inspector::next_new_number_token(category, &tokens);
                (
                    name.clone(),
                    RewriteOp::Upsert {
                        spec: refinel_core::UpsertTarget::NumberToken {
                            category,
                            name,
                            value,
                        },
                    },
                )
            }
        };
        self.inspector_ui
            .set_selected_theme_token(category, Some(new_name.clone()));
        self.inspector_ui.theme_token_menu_open = None;
        self.sync_theme_token_name_input(category, Some(&new_name), cx);
        window.focus(&self.focus_handle);
        self.send_commit_ops(vec![op]);
        cx.notify();
    }

    pub(super) fn delete_theme_token(
        &mut self,
        category: TokenCategory,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input_key = format!("tok_name:{}", category.as_str());
        self.client.cancel_debounced_commit(&input_key);
        let next_selected = self.client.snapshot.as_ref().and_then(|snap| {
            let names: Vec<&str> = match category {
                TokenCategory::Color => {
                    snap.tokens.colors.iter().map(|t| t.name.as_str()).collect()
                }
                TokenCategory::Space => {
                    snap.tokens.spaces.iter().map(|t| t.name.as_str()).collect()
                }
                TokenCategory::Radius => {
                    snap.tokens.radii.iter().map(|t| t.name.as_str()).collect()
                }
            };
            let idx = names.iter().position(|n| *n == name)?;
            let remaining: Vec<&str> = names.into_iter().filter(|n| *n != name).collect();
            if remaining.is_empty() {
                None
            } else {
                Some(remaining[idx.min(remaining.len() - 1)].to_string())
            }
        });
        if self.inspector_ui.selected_theme_token(category) == Some(name.as_str())
            || self.active_theme_token_name(category).as_deref() == Some(name.as_str())
        {
            self.inspector_ui
                .set_selected_theme_token(category, next_selected.clone());
            self.sync_theme_token_name_input(category, next_selected.as_deref(), cx);
        }
        window.focus(&self.focus_handle);
        self.send_commit_ops(vec![RewriteOp::Remove {
            target: refinel_core::RemoveTarget::Token,
            name,
            screen_name: None,
            category: Some(category),
            shared: false,
        }]);
        cx.notify();
    }

    pub(super) fn handle_inspector_input_event(
        &mut self,
        key: &str,
        ev: &TextInputEvent,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TextInputEvent::Changed(val) => {
                self.inspector_drafts.insert(key.to_string(), val.clone());
                if let Some(rest) = key.strip_prefix("comp_param:")
                    && let Some((comp_name, param_name)) = rest.split_once(':')
                {
                    let kind = self
                        .client
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.tokens.components.iter().find(|c| c.name == comp_name))
                        .and_then(|c| c.params.iter().find(|p| p.name == param_name))
                        .map(|p| p.kind.as_str())
                        .unwrap_or("string");
                    let typed = match kind {
                        "int" => val
                            .trim()
                            .parse::<i64>()
                            .map(RuntimeValue::Int)
                            .unwrap_or_else(|_| RuntimeValue::Str(val.clone())),
                        "float" => val
                            .trim()
                            .parse::<f64>()
                            .map(RuntimeValue::Float)
                            .unwrap_or_else(|_| RuntimeValue::Str(val.clone())),
                        "bool" => RuntimeValue::Bool(matches!(
                            val.trim().to_ascii_lowercase().as_str(),
                            "true" | "1" | "on"
                        )),
                        "color" => {
                            let trimmed = val.trim();
                            let is_token =
                                self.client.snapshot.as_ref().is_some_and(|s| {
                                    s.tokens.colors.iter().any(|c| c.name == trimmed)
                                });
                            if is_token {
                                RuntimeValue::Str(format!(":color/{trimmed}"))
                            } else {
                                RuntimeValue::Str(trimmed.to_string())
                            }
                        }
                        _ => RuntimeValue::Str(val.clone()),
                    };
                    if let Some(msg) = self
                        .client
                        .set_active_component_param(param_name.to_string(), typed)
                    {
                        self.backend.send(msg);
                    }
                    cx.notify();
                    return;
                }
                if let Some(asset_name) = key.strip_prefix("asset_path:") {
                    if refinel_core::validate_asset_path(val.trim()).is_ok() {
                        self.client.schedule_debounced_commit(
                            key,
                            350,
                            vec![RewriteOp::Upsert {
                                spec: refinel_core::UpsertTarget::Asset {
                                    name: asset_name.to_string(),
                                    path: val.trim().to_string(),
                                },
                            }],
                        );
                    }
                    cx.notify();
                    return;
                }
                if let Some(rest) = key.strip_prefix("str:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    self.client.set_live_node_override(
                        nid,
                        prop,
                        ResolvedPropValue::String { value: val.clone() },
                    );
                    if let Some(patch) = self.client.take_throttled_preview_patch() {
                        self.backend.send(patch);
                    }
                    if self.is_redundant_literal_string(nid, prop, val) {
                        self.client.cancel_debounced_commit(key);
                    } else {
                        self.client.schedule_debounced_commit(
                            key,
                            350,
                            vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.to_string(),
                                prop: prop.to_string(),
                                value: LiteralValue::Str(val.clone()),
                            }],
                        );
                    }
                } else if let Some(rest) = key.strip_prefix("num:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    let percent_mode = self.prop_input_is_percent(nid, prop);
                    if let Some((raw_clamped, raw_lit)) =
                        Self::parse_clamped_inspector_number(prop, val, percent_mode)
                    {
                        let is_pct = matches!(raw_lit, LiteralValue::Percent(_));
                        let clamped = self.clamp_constraint_pair(nid, prop, raw_clamped, is_pct);
                        let lit = if is_pct || (clamped - raw_clamped).abs() < 1e-6 {
                            raw_lit
                        } else {
                            LiteralValue::Int(clamped.round() as i64)
                        };
                        let live_value = if is_pct {
                            ResolvedPropValue::Percent { value: clamped }
                        } else {
                            ResolvedPropValue::Number { value: clamped }
                        };
                        self.client.set_live_node_override(nid, prop, live_value);
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                        let redundant = if matches!(lit, LiteralValue::Percent(_)) {
                            self.is_redundant_literal_percent(nid, prop, clamped)
                        } else {
                            self.is_redundant_literal_number(nid, prop, clamped)
                        };
                        if redundant {
                            self.client.cancel_debounced_commit(key);
                        } else {
                            self.client.schedule_debounced_commit(
                                key,
                                350,
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.to_string(),
                                    prop: prop.to_string(),
                                    value: lit,
                                }],
                            );
                        }
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                } else if let Some(rest) = key.strip_prefix("state_vp:")
                    && let Some((rest, slot)) = rest.rsplit_once(':')
                    && let Some((nid, sname)) = rest.rsplit_once(':')
                {
                    if let Ok(parsed) = val.trim().parse::<f64>()
                        && parsed.is_finite()
                        && let Some(cur) = self.current_state_viewport_condition(nid, sname)
                    {
                        let next = Self::apply_viewport_slot(cur, slot, parsed);
                        let edit_id = self.client.resolve_editable_node_id(nid);
                        if let Some(pending) = self.inspector_ui.pending_responsive_state.as_mut()
                            && pending.matches(&edit_id, sname)
                            && !pending.upsert_sent
                        {
                            pending.condition = next;
                        } else {
                            if let Some(pending) =
                                self.inspector_ui.pending_responsive_state.as_mut()
                                && pending.matches(&edit_id, sname)
                            {
                                pending.condition = next;
                            }
                            self.inspector_ui
                                .live_state_bp
                                .insert((edit_id.clone(), sname.to_string()), next);
                            self.client.schedule_debounced_commit(
                                key,
                                350,
                                vec![RewriteOp::SetNodeStateCondition {
                                    node_id: edit_id,
                                    state_name: sname.to_string(),
                                    when: next.to_expr_spec(),
                                }],
                            );
                        }
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                } else if let Some((nid, kf_index, channel)) = parse_keyframe_input_key(key) {
                    let edit_id = self.client.resolve_editable_node_id(&nid);
                    let draft_key = format!("motion_kf:{edit_id}");
                    if let Some((edit_id, encoded)) =
                        self.edited_keyframes_for_input(&nid, kf_index, channel, val)
                    {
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
                        if self.is_redundant_keyframes(&edit_id, &encoded) {
                            self.client.cancel_debounced_commit(&draft_key);
                        } else {
                            self.client.schedule_debounced_commit(
                                draft_key,
                                350,
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: edit_id,
                                    prop: "keyframes".to_string(),
                                    value: LiteralValue::Str(encoded),
                                }],
                            );
                        }
                    } else {
                        self.client.cancel_debounced_commit(&draft_key);
                    }
                } else if let Some(rest) = key.strip_prefix("font_custom:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    let menu_key = format!("{nid}:{prop}");
                    self.inspector_ui.font_menu_open_key = Some(menu_key);
                    self.inspector_ui
                        .font_drawer_scroll
                        .set_offset(point(px(0.0), px(0.0)));
                    let trimmed = val.trim();
                    if let Some(exact) = self.fonts.find_exact(trimmed).map(str::to_string) {
                        self.client.set_live_node_override(
                            nid,
                            prop,
                            ResolvedPropValue::String {
                                value: exact.clone(),
                            },
                        );
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                        if self.is_redundant_literal_string(nid, prop, &exact) {
                            self.client.cancel_debounced_commit(key);
                        } else {
                            self.client.schedule_debounced_commit(
                                key,
                                450,
                                vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.to_string(),
                                    prop: prop.to_string(),
                                    value: LiteralValue::Str(exact),
                                }],
                            );
                        }
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                } else if let Some(category) = Self::parse_theme_token_name_input_key(key) {
                    if let Ok(Some((old_name, new_name))) =
                        self.prepare_theme_token_rename(category, val)
                    {
                        self.client.schedule_debounced_commit(
                            key,
                            500,
                            vec![RewriteOp::Rename {
                                target: refinel_core::RenameTarget::Token,
                                from: Some(old_name),
                                to: new_name,
                                screen_name: None,
                                category: Some(category),
                            }],
                        );
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                } else if let Some(pk) = key.strip_prefix("hex:") {
                    let trimmed = val.trim();
                    if let Some(parsed) = theme::parse_hex_rgba(trimmed) {
                        let norm = theme::rgba_to_hex(parsed);
                        self.apply_live_hex_for_picker_key(pk, &norm);
                        if let Some((ops, redundant)) =
                            self.hex_commit_ops_for_picker_key(pk, &norm)
                        {
                            if redundant {
                                self.client.cancel_debounced_commit(key);
                            } else {
                                self.client.schedule_debounced_commit(key, 350, ops);
                            }
                        }
                    } else {
                        self.client.cancel_debounced_commit(key);
                    }
                }
                cx.notify();
            }
            TextInputEvent::Submitted(val) | TextInputEvent::Blurred(val) => {
                let is_submit = matches!(ev, TextInputEvent::Submitted(_));
                self.client.cancel_debounced_commit(key);
                let trimmed = val.trim().to_string();
                if let Some(rest) = key.strip_prefix("font_custom:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    if is_submit {
                        if !trimmed.is_empty() {
                            let resolved = self
                                .fonts
                                .find_exact(&trimmed)
                                .map(str::to_string)
                                .or_else(|| {
                                    self.fonts.filter_choices(&trimmed, None).into_iter().next()
                                })
                                .unwrap_or(trimmed);
                            self.inspector_drafts
                                .insert(key.to_string(), resolved.clone());
                            if let Some(entity) = self.inspector_inputs.get(key).cloned() {
                                entity.update(cx, |inp, cx| inp.set_text(resolved.clone(), cx));
                            }
                            if !self.is_redundant_literal_string(nid, prop, &resolved) {
                                self.client.set_live_node_override(
                                    nid,
                                    prop,
                                    ResolvedPropValue::String {
                                        value: resolved.clone(),
                                    },
                                );
                                self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                                    node_id: nid.to_string(),
                                    prop: prop.to_string(),
                                    value: LiteralValue::Str(resolved),
                                }]);
                            }
                        }
                        self.inspector_ui.font_menu_open_key = None;
                        self.inspector_ui
                            .font_drawer_scroll
                            .set_offset(point(px(0.0), px(0.0)));
                    } else if let Some(exact) = self.fonts.find_exact(&trimmed).map(str::to_string)
                        && !self.is_redundant_literal_string(nid, prop, &exact)
                    {
                        self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id: nid.to_string(),
                            prop: prop.to_string(),
                            value: LiteralValue::Str(exact),
                        }]);
                    }
                } else if let Some(rest) = key.strip_prefix("num:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                {
                    let percent_mode = self.prop_input_is_percent(nid, prop);
                    if let Some((raw_clamped, raw_lit)) =
                        Self::parse_clamped_inspector_number(prop, val, percent_mode)
                    {
                        let is_pct = matches!(raw_lit, LiteralValue::Percent(_));
                        let clamped = self.clamp_constraint_pair(nid, prop, raw_clamped, is_pct);
                        let lit = if is_pct || (clamped - raw_clamped).abs() < 1e-6 {
                            raw_lit
                        } else {
                            LiteralValue::Int(clamped.round() as i64)
                        };
                        let redundant = if is_pct {
                            self.is_redundant_literal_percent(nid, prop, clamped)
                        } else {
                            self.is_redundant_literal_number(nid, prop, clamped)
                        };
                        if !redundant {
                            self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                                node_id: nid.to_string(),
                                prop: prop.to_string(),
                                value: lit,
                            }]);
                        }
                    }
                } else if let Some(rest) = key.strip_prefix("state_vp:")
                    && let Some((rest, slot)) = rest.rsplit_once(':')
                    && let Some((nid, sname)) = rest.rsplit_once(':')
                {
                    if let Ok(parsed) = trimmed.parse::<f64>()
                        && parsed.is_finite()
                        && let Some(cur) = self.current_state_viewport_condition(nid, sname)
                    {
                        let next = Self::apply_viewport_slot(cur, slot, parsed);
                        let edit_id = self.client.resolve_editable_node_id(nid);
                        if let Some(pending) = self.inspector_ui.pending_responsive_state.as_mut()
                            && pending.matches(&edit_id, sname)
                            && !pending.upsert_sent
                        {
                            pending.condition = next;
                        } else {
                            if let Some(pending) =
                                self.inspector_ui.pending_responsive_state.as_mut()
                                && pending.matches(&edit_id, sname)
                            {
                                pending.condition = next;
                            }
                            self.inspector_ui
                                .live_state_bp
                                .remove(&(edit_id.clone(), sname.to_string()));
                            self.send_commit_ops(vec![RewriteOp::SetNodeStateCondition {
                                node_id: edit_id,
                                state_name: sname.to_string(),
                                when: next.to_expr_spec(),
                            }]);
                        }
                    }
                } else if let Some((nid, kf_index, channel)) = parse_keyframe_input_key(key) {
                    let edit_id = self.client.resolve_editable_node_id(&nid);
                    let draft_key = format!("motion_kf:{edit_id}");
                    self.client.cancel_debounced_commit(&draft_key);
                    if let Some((edit_id, encoded)) =
                        self.edited_keyframes_for_input(&nid, kf_index, channel, val)
                        && !self.is_redundant_keyframes(&edit_id, &encoded)
                    {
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
                        self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                            node_id: edit_id,
                            prop: "keyframes".to_string(),
                            value: LiteralValue::Str(encoded),
                        }]);
                    }
                } else if let Some(rest) = key.strip_prefix("str:")
                    && let Some((nid, prop)) = rest.rsplit_once(':')
                    && !self.is_redundant_literal_string(nid, prop, val)
                {
                    self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                        node_id: nid.to_string(),
                        prop: prop.to_string(),
                        value: LiteralValue::Str(val.clone()),
                    }]);
                } else if let Some(category) = Self::parse_theme_token_name_input_key(key) {
                    match self.prepare_theme_token_rename(category, val) {
                        Ok(Some((old_name, new_name))) => {
                            self.sync_theme_token_name_input(category, Some(&new_name), cx);
                            self.send_commit_ops(vec![RewriteOp::Rename {
                                target: refinel_core::RenameTarget::Token,
                                from: Some(old_name),
                                to: new_name,
                                screen_name: None,
                                category: Some(category),
                            }]);
                        }
                        Ok(None) => {
                            if trimmed.is_empty() {
                                let cur = self.active_theme_token_name(category);
                                self.sync_theme_token_name_input(category, cur.as_deref(), cx);
                            }
                        }
                        Err(msg) => {
                            self.client.show_toast(msg);
                            let cur = self.active_theme_token_name(category);
                            self.sync_theme_token_name_input(category, cur.as_deref(), cx);
                        }
                    }
                } else if let Some(pk) = key.strip_prefix("hex:")
                    && let Some(parsed) = theme::parse_hex_rgba(&trimmed)
                {
                    let norm = theme::rgba_to_hex(parsed);
                    if let Some((ops, redundant)) = self.hex_commit_ops_for_picker_key(pk, &norm)
                        && !redundant
                    {
                        self.send_commit_ops(ops);
                    }
                }
                cx.notify();
            }
        }
    }

    pub(super) fn apply_slider_drag(
        &mut self,
        target: &SliderTarget,
        bounds: Bounds<Pixels>,
        pointer_x: Pixels,
    ) -> f64 {
        let frac = widgets::slider_fraction_from_x(bounds, pointer_x);
        match target {
            SliderTarget::Weight {
                node_id,
                prop,
                steps,
            } => {
                let max_idx = steps.len().saturating_sub(1) as f64;
                let idx = ((frac * max_idx).round() as usize).min(steps.len().saturating_sub(1));
                let chosen = steps[idx];
                self.client.set_live_node_override(
                    node_id,
                    prop,
                    ResolvedPropValue::Keyword {
                        value: chosen.keyword().to_string(),
                    },
                );
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                idx as f64
            }
            SliderTarget::NodeNumber {
                node_id,
                prop,
                min,
                max,
                percent,
            } => {
                let raw = min + frac * (max - min);
                let (val, live_value) = if matches!(prop.as_str(), "opacity" | "scale") {
                    let pct = raw.round().clamp(*min, *max);
                    let factor = (pct / 100.0).clamp(if prop == "scale" { 0.1 } else { 0.0 }, 3.0);
                    (pct, ResolvedPropValue::Number { value: factor })
                } else {
                    let raw_val = if prop == "aspect-ratio" {
                        snap_aspect_ratio_slider_literal(slider_t_to_aspect_ratio(frac)).0
                    } else if matches!(prop.as_str(), "letter-spacing" | "step") {
                        ((raw * 100.0).round() / 100.0).clamp(*min, *max)
                    } else {
                        raw.round().clamp(*min, *max)
                    };
                    let val = self.clamp_constraint_pair(node_id, prop, raw_val, *percent);
                    let lv = if *percent {
                        ResolvedPropValue::Percent { value: val }
                    } else {
                        ResolvedPropValue::Number { value: val }
                    };
                    (val, lv)
                };
                self.client
                    .set_live_node_override(node_id, prop, live_value);
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                val
            }
            SliderTarget::BgAlpha {
                node_id,
                prop,
                base_hex,
            } => {
                let alpha_pct = (frac * 100.0).round().clamp(0.0, 100.0);
                let mut rgba = theme::parse_hex_rgba(base_hex).unwrap_or(gpui::Rgba {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                });
                rgba.a = (alpha_pct / 100.0) as f32;
                let hex = theme::rgba_to_hex(rgba);
                self.client.set_live_node_override(
                    node_id,
                    prop,
                    ResolvedPropValue::Color {
                        light: hex.clone(),
                        dark: hex,
                    },
                );
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                alpha_pct
            }
            SliderTarget::GradientAngle { node_id, prop } => {
                let deg = (frac * 360.0).round().clamp(0.0, 360.0);
                if let Some((_, stops)) = self.current_gradient_for_node(node_id, prop) {
                    self.client.set_live_node_override(
                        node_id,
                        prop,
                        ResolvedPropValue::LinearGradient { angle: deg, stops },
                    );
                    if let Some(patch) = self.client.take_throttled_preview_patch() {
                        self.backend.send(patch);
                    }
                }
                deg
            }
            SliderTarget::GradientStopPosition {
                node_id,
                prop,
                stop_index,
            } => {
                let pct = (frac * 100.0).round().clamp(0.0, 100.0);
                if let Some((angle, mut stops)) = self.current_gradient_for_node(node_id, prop)
                    && *stop_index < stops.len()
                {
                    stops[*stop_index].position = pct / 100.0;
                    stops[*stop_index].explicit_position = true;
                    let next_val = match angle {
                        Some(a) => ResolvedPropValue::LinearGradient { angle: a, stops },
                        None => ResolvedPropValue::RadialGradient { stops },
                    };
                    self.client.set_live_node_override(node_id, prop, next_val);
                    if let Some(patch) = self.client.take_throttled_preview_patch() {
                        self.backend.send(patch);
                    }
                }
                pct
            }
            SliderTarget::TokenNumber {
                category,
                token_name,
                min,
                max,
            } => {
                let val = (min + frac * (max - min)).round().clamp(*min, *max);
                self.client
                    .set_live_number_token_override(*category, token_name, val);
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                val
            }
            SliderTarget::MotionKeyframe {
                node_id,
                keyframe_index,
                channel,
                min,
                max,
            } => {
                let raw = min + frac * (max - min);
                let val = if *channel == KeyframeChannel::Scale {
                    ((raw * 100.0).round() / 100.0).clamp(*min, *max)
                } else {
                    raw.round().clamp(*min, *max)
                };
                let mut keyframes = self
                    .current_motion_keyframes_for_node(node_id)
                    .unwrap_or_else(default_custom_keyframes);
                let applied = if *keyframe_index < keyframes.len() {
                    update_keyframe_channel(&mut keyframes, *keyframe_index, *channel, val)
                } else {
                    val
                };
                let encoded = format_keyframes(&keyframes);
                self.client.set_live_node_override(
                    node_id,
                    "keyframes",
                    ResolvedPropValue::String { value: encoded },
                );
                if let Some(patch) = self.client.take_throttled_preview_patch() {
                    self.backend.send(patch);
                }
                applied
            }
            SliderTarget::StateViewportBreakpoint {
                node_id,
                state_name,
                condition,
                slot,
            } => {
                let raw_val = 240.0 + frac * (1600.0 - 240.0);
                let stepped = (raw_val / 4.0).round() * 4.0;
                let base = self
                    .inspector_ui
                    .live_state_bp
                    .get(&(node_id.clone(), state_name.clone()))
                    .copied()
                    .unwrap_or(*condition);
                let next = Self::apply_viewport_slot(base, slot, stepped);
                if let Some(pending) = self.inspector_ui.pending_responsive_state.as_mut()
                    && pending.matches(node_id, state_name)
                    && !pending.upsert_sent
                {
                    pending.condition = next;
                } else {
                    if let Some(pending) = self.inspector_ui.pending_responsive_state.as_mut()
                        && pending.matches(node_id, state_name)
                    {
                        pending.condition = next;
                    }
                    self.inspector_ui
                        .live_state_bp
                        .insert((node_id.clone(), state_name.clone()), next);
                }
                match (next, *slot) {
                    (ViewportCondition::Between { min, .. }, "min") => min,
                    (ViewportCondition::Between { max, .. }, "max") => max,
                    (
                        ViewportCondition::Below { width, .. }
                        | ViewportCondition::AtLeast { width, .. },
                        _,
                    ) => width,
                    _ => stepped,
                }
            }
        }
    }

    pub(super) fn commit_slider_target(&mut self, target: SliderTarget, final_value: f64) {
        let ops = match target {
            SliderTarget::Weight {
                node_id,
                prop,
                steps,
            } => {
                let idx = (final_value.round() as usize).min(steps.len().saturating_sub(1));
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Keyword(steps[idx].keyword().to_string()),
                }]
            }
            SliderTarget::NodeNumber {
                node_id,
                prop,
                percent,
                ..
            } => {
                let clamped = self.clamp_constraint_pair(&node_id, &prop, final_value, percent);
                let value = if matches!(prop.as_str(), "opacity" | "scale") {
                    let factor = (clamped.round() / 100.0)
                        .clamp(if prop == "scale" { 0.1 } else { 0.0 }, 3.0);
                    if (factor - factor.round()).abs() < 1e-6 {
                        LiteralValue::Int(factor.round() as i64)
                    } else {
                        LiteralValue::Float(factor)
                    }
                } else if percent {
                    LiteralValue::Percent(clamped.clamp(0.0, 100.0))
                } else if prop == "aspect-ratio" {
                    snap_aspect_ratio_slider_literal(clamped).1
                } else if prop == "columns" {
                    LiteralValue::Int(clamped.round().clamp(1.0, 12.0) as i64)
                } else if matches!(prop.as_str(), "letter-spacing" | "step") {
                    let snapped = (clamped * 100.0).round() / 100.0;
                    if (snapped - snapped.round()).abs() < 1e-6 {
                        LiteralValue::Int(snapped.round() as i64)
                    } else {
                        LiteralValue::Float(snapped)
                    }
                } else {
                    LiteralValue::Int(clamped.round() as i64)
                };
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value,
                }]
            }
            SliderTarget::BgAlpha {
                node_id,
                prop,
                base_hex,
            } => {
                let mut rgba = theme::parse_hex_rgba(&base_hex).unwrap_or(gpui::Rgba {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                });
                rgba.a = (final_value.round().clamp(0.0, 100.0) / 100.0) as f32;
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Str(theme::rgba_to_hex(rgba)),
                }]
            }
            SliderTarget::GradientAngle { node_id, prop } => {
                if let Some((_, stops)) = self.current_gradient_for_node(&node_id, &prop) {
                    vec![RewriteOp::SetNodePropValue {
                        node_id,
                        prop,
                        value: inspector::gradient_to_prop_value_spec(final_value, &stops),
                    }]
                } else {
                    Vec::new()
                }
            }
            SliderTarget::GradientStopPosition {
                node_id,
                prop,
                stop_index,
            } => {
                if let Some((angle, mut stops)) = self.current_gradient_for_node(&node_id, &prop)
                    && stop_index < stops.len()
                {
                    stops[stop_index].position = (final_value.round().clamp(0.0, 100.0)) / 100.0;
                    stops[stop_index].explicit_position = true;
                    vec![RewriteOp::SetNodePropValue {
                        node_id,
                        prop,
                        value: inspector::gradient_kind_to_prop_value_spec(angle, &stops),
                    }]
                } else {
                    Vec::new()
                }
            }
            SliderTarget::TokenNumber {
                category,
                token_name,
                ..
            } => vec![RewriteOp::UpdateNumberToken {
                category,
                name: token_name,
                value: final_value.round(),
            }],
            SliderTarget::MotionKeyframe { node_id, .. } => {
                let keyframes = self
                    .current_motion_keyframes_for_node(&node_id)
                    .unwrap_or_else(default_custom_keyframes);
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop: "keyframes".to_string(),
                    value: LiteralValue::Str(format_keyframes(&keyframes)),
                }]
            }
            SliderTarget::StateViewportBreakpoint {
                node_id,
                state_name,
                condition,
                slot,
            } => {
                if let Some(pending) = self.inspector_ui.pending_responsive_state.as_mut()
                    && pending.matches(&node_id, &state_name)
                    && !pending.upsert_sent
                {
                    pending.condition =
                        Self::apply_viewport_slot(pending.condition, slot, final_value);
                    Vec::new()
                } else {
                    let next = self
                        .inspector_ui
                        .live_state_bp
                        .remove(&(node_id.clone(), state_name.clone()))
                        .unwrap_or_else(|| Self::apply_viewport_slot(condition, slot, final_value));
                    if let Some(pending) = self.inspector_ui.pending_responsive_state.as_mut()
                        && pending.matches(&node_id, &state_name)
                    {
                        pending.condition = next;
                    }
                    vec![RewriteOp::SetNodeStateCondition {
                        node_id,
                        state_name,
                        when: next.to_expr_spec(),
                    }]
                }
            }
        };
        if !ops.is_empty() {
            self.send_commit_ops(ops);
        }
    }

    pub(super) fn apply_hsv_update(
        &mut self,
        target: &ColorTarget,
        next_hsv: (f32, f32, f32),
    ) -> String {
        let (h, s, v) = next_hsv;
        let rgba = theme::hsv_to_rgba(h, s, v, 1.0);
        let hex = theme::rgba_to_hex(rgba);
        match target {
            ColorTarget::LiteralNodeProp {
                picker_key,
                node_id,
                prop,
            } => {
                self.inspector_ui
                    .hsv_cache
                    .insert(picker_key.clone(), (h, s, v));
                self.inspector_ui
                    .color_last_synced_hex
                    .insert(picker_key.clone(), hex.clone());
                self.client.set_live_node_override(
                    node_id,
                    prop,
                    ResolvedPropValue::Color {
                        light: hex.clone(),
                        dark: hex.clone(),
                    },
                );
            }
            ColorTarget::TokenColor {
                picker_key,
                token_name,
                is_dark,
                other_hex,
            } => {
                self.inspector_ui
                    .hsv_cache
                    .insert(picker_key.clone(), (h, s, v));
                self.inspector_ui
                    .color_last_synced_hex
                    .insert(picker_key.clone(), hex.clone());
                let (light, dark) = if *is_dark {
                    (other_hex.clone(), hex.clone())
                } else {
                    (hex.clone(), other_hex.clone())
                };
                self.client
                    .set_live_color_token_override(token_name, light, dark);
            }
            ColorTarget::GradientStop {
                picker_key,
                node_id,
                prop,
                stop_index,
            } => {
                self.inspector_ui
                    .hsv_cache
                    .insert(picker_key.clone(), (h, s, v));
                self.inspector_ui
                    .color_last_synced_hex
                    .insert(picker_key.clone(), hex.clone());
                if let Some((angle, mut stops)) = self.current_gradient_for_node(node_id, prop)
                    && *stop_index < stops.len()
                {
                    stops[*stop_index].light = hex.clone();
                    stops[*stop_index].dark = hex.clone();
                    stops[*stop_index].token = None;
                    let next_val = match angle {
                        Some(a) => ResolvedPropValue::LinearGradient { angle: a, stops },
                        None => ResolvedPropValue::RadialGradient { stops },
                    };
                    self.client.set_live_node_override(node_id, prop, next_val);
                }
            }
        }
        if let Some(patch) = self.client.take_throttled_preview_patch() {
            self.backend.send(patch);
        }
        hex
    }

    pub(super) fn commit_color_target(&mut self, target: ColorTarget, final_hex: String) {
        let ops = match target {
            ColorTarget::LiteralNodeProp { node_id, prop, .. } => {
                vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop,
                    value: LiteralValue::Str(final_hex),
                }]
            }
            ColorTarget::TokenColor {
                token_name,
                is_dark,
                ..
            } => vec![RewriteOp::UpdateColorToken {
                name: token_name,
                light: (!is_dark).then(|| final_hex.clone()),
                dark: is_dark.then_some(final_hex),
            }],
            ColorTarget::GradientStop {
                node_id,
                prop,
                stop_index,
                ..
            } => {
                if let Some((angle, mut stops)) = self.current_gradient_for_node(&node_id, &prop)
                    && stop_index < stops.len()
                {
                    stops[stop_index].light = final_hex.clone();
                    stops[stop_index].dark = final_hex;
                    stops[stop_index].token = None;
                    vec![RewriteOp::SetNodePropValue {
                        node_id,
                        prop,
                        value: inspector::gradient_kind_to_prop_value_spec(angle, &stops),
                    }]
                } else {
                    Vec::new()
                }
            }
        };
        if !ops.is_empty() {
            self.send_commit_ops(ops);
        }
    }

    pub(super) fn on_root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_option_modifier(window, cx);

        if let Some(drag) = self.active_drag.clone() {
            match drag {
                ActivePointerDrag::Popover {
                    start_pos,
                    start_offset,
                } => {
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    self.popover_offset = (start_offset.0 + dx, start_offset.1 + dy);
                    cx.notify();
                    return;
                }
                ActivePointerDrag::ChatPopover {
                    start_pos,
                    start_offset,
                } => {
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    self.chat_popover_offset = (start_offset.0 + dx, start_offset.1 + dy);
                    cx.notify();
                    return;
                }
                ActivePointerDrag::Slider { target, bounds, .. } => {
                    let next_val = self.apply_slider_drag(&target, bounds, event.position.x);
                    self.active_drag = Some(ActivePointerDrag::Slider {
                        target,
                        bounds,
                        last_value: next_val,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::HsvSv { target, bounds, .. } => {
                    let pk = match &target {
                        ColorTarget::LiteralNodeProp { picker_key, .. }
                        | ColorTarget::TokenColor { picker_key, .. }
                        | ColorTarget::GradientStop { picker_key, .. } => picker_key.as_str(),
                    };
                    let (h, _, _) = *self
                        .inspector_ui
                        .hsv_cache
                        .get(pk)
                        .unwrap_or(&(0.6, 0.7, 0.9));
                    let s = ((f32::from(event.position.x) - f32::from(bounds.origin.x))
                        / f32::from(bounds.size.width).max(1.0))
                    .clamp(0.0, 1.0);
                    let v = (1.0
                        - (f32::from(event.position.y) - f32::from(bounds.origin.y))
                            / f32::from(bounds.size.height).max(1.0))
                    .clamp(0.0, 1.0);
                    let hex = self.apply_hsv_update(&target, (h, s, v));
                    self.active_drag = Some(ActivePointerDrag::HsvSv {
                        target,
                        bounds,
                        last_hex: hex,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::HsvHue { target, bounds, .. } => {
                    let pk = match &target {
                        ColorTarget::LiteralNodeProp { picker_key, .. }
                        | ColorTarget::TokenColor { picker_key, .. }
                        | ColorTarget::GradientStop { picker_key, .. } => picker_key.as_str(),
                    };
                    let (_, s, v) = *self
                        .inspector_ui
                        .hsv_cache
                        .get(pk)
                        .unwrap_or(&(0.6, 0.7, 0.9));
                    let h = ((f32::from(event.position.x) - f32::from(bounds.origin.x))
                        / f32::from(bounds.size.width).max(1.0))
                    .clamp(0.0, 0.9999);
                    let hex = self.apply_hsv_update(&target, (h, s, v));
                    self.active_drag = Some(ActivePointerDrag::HsvHue {
                        target,
                        bounds,
                        last_hex: hex,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::CanvasSpacing {
                    node_id,
                    kind,
                    start_value,
                    start_pos,
                    changed,
                    ..
                } => {
                    let delta = match kind {
                        SpacingHandleKind::Padding => {
                            (f32::from(start_pos.x) - f32::from(event.position.x)) as f64
                        }
                        SpacingHandleKind::Gap => {
                            let reg = self.bounds_reg.borrow();
                            let is_h = reg.nodes.get(&node_id).is_some_and(|g| g.is_hstack);
                            if is_h {
                                (f32::from(event.position.x) - f32::from(start_pos.x)) as f64
                            } else {
                                (f32::from(event.position.y) - f32::from(start_pos.y)) as f64
                            }
                        }
                    };
                    let max_val = start_value.max(64.0);
                    let next_val = (start_value + delta * 0.5).round().clamp(0.0, max_val);
                    let now_changed = changed || (next_val - start_value).abs() > 1e-6;
                    if now_changed {
                        let prop_name = match kind {
                            SpacingHandleKind::Padding => {
                                Self::padding_handle_prop(&self.client, &node_id)
                            }
                            SpacingHandleKind::Gap => "gap",
                        };
                        self.client.set_live_node_override(
                            &node_id,
                            prop_name,
                            ResolvedPropValue::Number { value: next_val },
                        );
                        if let Some(patch) = self.client.take_throttled_preview_patch() {
                            self.backend.send(patch);
                        }
                    }
                    self.active_drag = Some(ActivePointerDrag::CanvasSpacing {
                        node_id,
                        kind,
                        start_value,
                        start_pos,
                        current_value: next_val,
                        changed: now_changed,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::CanvasReorder {
                    node_id,
                    start_pos,
                    engaged,
                    ..
                } => {
                    if !engaged && !self.client.is_edit_mode() {
                        self.active_drag = None;
                        cx.notify();
                        return;
                    }
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    let now_engaged = engaged || (dx * dx + dy * dy).sqrt() > 6.0;
                    let drop_preview = if now_engaged {
                        self.bounds_reg
                            .borrow()
                            .compute_drop_target(&node_id, event.position)
                    } else {
                        None
                    };
                    self.active_drag = Some(ActivePointerDrag::CanvasReorder {
                        node_id,
                        start_pos,
                        engaged: now_engaged,
                        drop_preview,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::MotionCurve {
                    node_id,
                    bounds,
                    handle,
                    ..
                } => {
                    let curve = self.apply_curve_drag(&node_id, handle, bounds, event.position);
                    self.active_drag = Some(ActivePointerDrag::MotionCurve {
                        node_id,
                        bounds,
                        handle,
                        last_curve: curve,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::CanvasSlider {
                    state_name,
                    is_int,
                    min,
                    max,
                    step,
                    bounds,
                    on_change,
                    change_event_source,
                } => {
                    self.apply_canvas_slider_value(
                        &state_name,
                        is_int,
                        min,
                        max,
                        step,
                        bounds,
                        event.position.x,
                        &on_change,
                        change_event_source.as_deref(),
                    );
                    self.active_drag = Some(ActivePointerDrag::CanvasSlider {
                        state_name,
                        is_int,
                        min,
                        max,
                        step,
                        bounds,
                        on_change,
                        change_event_source,
                    });
                    cx.notify();
                    return;
                }
                ActivePointerDrag::ViewportResize {
                    axis,
                    start_pos,
                    start_w,
                    start_h,
                    centered_x,
                } => {
                    let dx = f32::from(event.position.x) - f32::from(start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(start_pos.y);
                    let (next_w, next_h) = viewport::compute_resized_dimensions(
                        axis, start_w, start_h, dx, dy, centered_x,
                    );
                    self.viewport_last_responsive_size = (next_w, next_h);
                    self.client.viewport = ViewportConfig::Responsive {
                        width: next_w,
                        height: next_h,
                    };
                    self.viewport_width_input
                        .update(cx, |inp, cx| inp.set_text(next_w.to_string(), cx));
                    self.viewport_height_input
                        .update(cx, |inp, cx| inp.set_text(next_h.to_string(), cx));
                    cx.notify();
                    return;
                }
            }
        }

        // Cancel pending Run-Mode long-press if mode changed or pointer moved outside the node.
        if let Some(lp) = &self.pending_long_press {
            let cancel = if self.client.is_edit_mode() || self.client.is_comparing_variants() {
                true
            } else {
                let reg = self.bounds_reg.borrow();
                if let Some(geom) = reg.nodes.get(&lp.node_id) {
                    !geom.bounds.contains(&event.position)
                } else {
                    let dx = f32::from(event.position.x) - f32::from(lp.start_pos.x);
                    let dy = f32::from(event.position.y) - f32::from(lp.start_pos.y);
                    (dx * dx + dy * dy).sqrt() > 12.0
                }
            };
            if cancel {
                self.pending_long_press = None;
            }
        }

        // Hover tracking in Edit Mode / Run Mode
        if self.client.is_edit_mode() && !self.client.is_comparing_variants() {
            let (hit_handle, hit_node) = {
                let reg = self.bounds_reg.borrow();
                let handle = reg.hit_test_spacing_handle(event.position);
                let node = if handle.is_some() {
                    None
                } else {
                    reg.hit_test_deepest(event.position).map(|g| g.id.clone())
                };
                (handle, node)
            };
            if hit_handle != self.hovered_spacing_handle || hit_node != self.hovered_canvas_node {
                self.hovered_spacing_handle = hit_handle;
                self.hovered_canvas_node = hit_node;
                cx.notify();
            }
        } else {
            if self.hovered_canvas_node.is_some() || self.hovered_spacing_handle.is_some() {
                self.hovered_canvas_node = None;
                self.hovered_spacing_handle = None;
                cx.notify();
            }
            if !self.client.is_comparing_variants() {
                let next_hovered = {
                    let reg = self.bounds_reg.borrow();
                    if reg.has_hover_tracking() {
                        reg.hit_test_hovered_tracked(event.position)
                    } else {
                        std::collections::BTreeSet::new()
                    }
                };
                if self.runtime_interaction.hovered != next_hovered {
                    self.runtime_interaction.hovered = next_hovered;
                    self.sync_runtime_interaction_state();
                }
            }
        }
    }

    pub(super) fn on_root_capture_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        if self.client.is_edit_mode() || self.client.is_comparing_variants() {
            return;
        }
        let (next_pressed, next_focus) = {
            let reg = self.bounds_reg.borrow();
            let pressed = if reg.has_press_tracking() {
                reg.hit_test_pressed_tracked(event.position)
            } else {
                std::collections::BTreeSet::new()
            };
            let focused = if reg.has_focus_tracking() {
                reg.hit_test_deepest_focus_tracked(event.position)
            } else {
                None
            };
            (pressed, focused)
        };
        let mut changed = false;
        if self.runtime_interaction.pressed != next_pressed {
            self.runtime_interaction.pressed = next_pressed;
            changed = true;
        }
        if self.bounds_reg.borrow().has_focus_tracking()
            && self.runtime_interaction.focused != next_focus
        {
            self.runtime_interaction.focused = next_focus;
            changed = true;
        }
        if changed {
            self.sync_runtime_interaction_state();
        }
    }

    pub(super) fn sync_runtime_interaction_state(&mut self) {
        if self.runtime_interaction != self.sent_runtime_interaction {
            self.sent_runtime_interaction = self.runtime_interaction.clone();
            self.backend.send(ClientMessage::SetInteractionState {
                interaction: self.runtime_interaction.clone(),
            });
        }
    }

    pub(super) fn clear_runtime_interaction_state(&mut self) {
        if !self.runtime_interaction.hovered.is_empty()
            || !self.runtime_interaction.pressed.is_empty()
            || self.runtime_interaction.focused.is_some()
        {
            self.runtime_interaction = refinel_core::InteractionState::default();
            self.sync_runtime_interaction_state();
        }
    }

    pub(super) fn on_root_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_option_modifier(window, cx);
        if let Some(lp) = self.pending_long_press.take()
            && !self.client.is_edit_mode()
            && !self.client.is_comparing_variants()
        {
            let still_inside = {
                let reg = self.bounds_reg.borrow();
                reg.nodes
                    .get(&lp.node_id)
                    .is_none_or(|geom| geom.bounds.contains(&event.position))
            };
            if still_inside {
                if let Some((action, args)) = lp.tap_fallback {
                    self.backend
                        .send(ClientMessage::InvokeAction { action, args });
                }
                if let Some(source_id) = lp.tap_event_source {
                    self.backend.send(ClientMessage::InvokeEvent {
                        event: "tap".to_string(),
                        source_id,
                    });
                }
            }
        }
        if !self.runtime_interaction.pressed.is_empty() {
            self.runtime_interaction.pressed.clear();
            self.sync_runtime_interaction_state();
        }

        let Some(drag) = self.active_drag.take() else {
            return;
        };
        match drag {
            ActivePointerDrag::Popover { .. } => {
                self.studio_state.popover_offset = self.popover_offset;
                self.schedule_studio_state_save(200);
            }
            ActivePointerDrag::ChatPopover { .. } => {
                self.studio_state.chat_popover_offset = self.chat_popover_offset;
                self.schedule_studio_state_save(200);
            }
            ActivePointerDrag::Slider {
                target, last_value, ..
            } => {
                self.commit_slider_target(target, last_value);
                self.backend
                    .send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::HsvSv {
                target, last_hex, ..
            }
            | ActivePointerDrag::HsvHue {
                target, last_hex, ..
            } => {
                self.commit_color_target(target, last_hex);
                self.backend
                    .send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::CanvasSpacing {
                node_id,
                kind,
                current_value,
                changed,
                ..
            } => {
                if changed {
                    let prop = match kind {
                        SpacingHandleKind::Padding => {
                            Self::padding_handle_prop(&self.client, &node_id)
                        }
                        SpacingHandleKind::Gap => "gap",
                    };
                    self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                        node_id,
                        prop: prop.to_string(),
                        value: LiteralValue::Int(current_value.round() as i64),
                    }]);
                }
                self.backend
                    .send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::CanvasReorder {
                node_id,
                engaged,
                drop_preview,
                ..
            } => {
                if engaged && let Some(drop) = drop_preview {
                    self.send_commit_ops(vec![RewriteOp::MoveNode {
                        node_id,
                        target_parent_id: drop.target_parent_id,
                        index: drop.index,
                    }]);
                }
            }
            ActivePointerDrag::MotionCurve {
                node_id,
                last_curve,
                ..
            } => {
                self.send_commit_ops(vec![RewriteOp::SetNodePropLiteral {
                    node_id,
                    prop: "easing".to_string(),
                    value: LiteralValue::Str(last_curve.encode()),
                }]);
                self.backend
                    .send(ClientMessage::SetDragLock { active: false });
            }
            ActivePointerDrag::CanvasSlider { .. } => {}
            ActivePointerDrag::ViewportResize { .. } => {
                self.schedule_studio_settings_save(50);
            }
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_canvas_slider_value(
        &mut self,
        state_name: &str,
        is_int: bool,
        min: f64,
        max: f64,
        step: Option<f64>,
        bounds: Bounds<Pixels>,
        pointer_x: Pixels,
        on_change: &Option<(String, Vec<RuntimeValue>)>,
        change_event_source: Option<&str>,
    ) {
        let knob_r = 8.0_f64;
        let track_x0 = f32::from(bounds.origin.x) as f64 + knob_r;
        let track_w = (f32::from(bounds.size.width) as f64 - knob_r * 2.0).max(1.0);
        let frac = ((f32::from(pointer_x) as f64 - track_x0) / track_w).clamp(0.0, 1.0);
        let mut val = min + (max - min) * frac;
        if let Some(st) = step
            && st > 0.0
        {
            val = min + ((val - min) / st).round() * st;
        }
        val = val.clamp(min, max);
        let next_rv = if is_int {
            RuntimeValue::Int(val.round() as i64)
        } else {
            RuntimeValue::Float((val * 100.0).round() / 100.0)
        };
        let unchanged = self
            .client
            .snapshot
            .as_ref()
            .and_then(|s| s.state.get(state_name))
            .is_some_and(|cur| *cur == next_rv);
        if !unchanged {
            self.backend.send(ClientMessage::SetState {
                name: state_name.to_string(),
                value: next_rv,
            });
            if let Some((action, args)) = on_change {
                self.backend.send(ClientMessage::InvokeAction {
                    action: action.clone(),
                    args: args.clone(),
                });
            }
            if let Some(source_id) = change_event_source {
                self.backend.send(ClientMessage::InvokeEvent {
                    event: "change".to_string(),
                    source_id: source_id.to_string(),
                });
            }
        }
    }

    pub(super) fn is_ui_test_active(&self) -> bool {
        self.ui_test.as_ref().is_some_and(UiTestDriver::is_active)
    }

    pub(super) fn resolve_option_held(&self, window: &Window) -> bool {
        if self.is_ui_test_active() {
            return self.ui_test_option_held;
        }
        if !window.is_window_active() {
            return false;
        }
        if let Some(os_alt) = theme::live_os_option_key_pressed() {
            return os_alt;
        }
        window.modifiers().alt
    }

    pub(super) fn apply_option_held(&mut self, held: bool) -> bool {
        if self.client.is_option_held != held {
            self.client.set_option_held(held);
            if self.client.is_edit_mode() {
                self.pending_long_press = None;
            } else {
                self.hovered_canvas_node = None;
                self.hovered_spacing_handle = None;
                if matches!(
                    self.active_drag,
                    Some(ActivePointerDrag::CanvasReorder { engaged: false, .. })
                ) {
                    self.active_drag = None;
                }
            }
            true
        } else {
            false
        }
    }

    pub(super) fn set_option_held_state(&mut self, held: bool, cx: &mut Context<Self>) -> bool {
        if self.apply_option_held(held) {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(super) fn sync_option_modifier(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let held = self.resolve_option_held(window);
        self.set_option_held_state(held, cx)
    }

    pub(super) fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = if self.is_ui_test_active() {
            self.ui_test_option_held
        } else if !window.is_window_active() {
            false
        } else if let Some(os_alt) = theme::live_os_option_key_pressed() {
            event.modifiers.alt && os_alt
        } else {
            event.modifiers.alt
        };
        self.set_option_held_state(held, cx);
    }

    pub(super) fn action_toggle_edit_mode(
        &mut self,
        _: &ToggleEditMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.client.toggle_pinned_edit_mode();
        if self.client.is_edit_mode() {
            self.pending_long_press = None;
        }
        cx.notify();
    }

    pub(super) fn action_undo(
        &mut self,
        _: &StudioUndo,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.client.can_undo {
            self.client.cancel_pending_debounced_commits();
            self.inspector_ui.armed_state_overrides.clear();
            self.inspector_ui.state_prop_menu_open = false;
            self.backend.send(ClientMessage::Undo);
            cx.notify();
        }
    }

    pub(super) fn action_redo(
        &mut self,
        _: &StudioRedo,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.client.can_redo {
            self.client.cancel_pending_debounced_commits();
            self.inspector_ui.armed_state_overrides.clear();
            self.inspector_ui.state_prop_menu_open = false;
            self.backend.send(ClientMessage::Redo);
            cx.notify();
        }
    }

    pub(super) fn toggle_prop_state_override(
        &mut self,
        node_id: &str,
        state_name: &str,
        prop: &str,
        enabled: bool,
    ) {
        let edit_id = self.client.resolve_editable_node_id(node_id);
        let state_target = crate::backend::state_target_node_id(&edit_id, state_name);
        let arm_key = (edit_id, state_name.to_string(), prop.to_string());

        if enabled {
            self.inspector_ui.state_prop_menu_open = false;
            self.inspector_ui.armed_state_overrides.insert(arm_key);
        } else {
            self.inspector_ui.armed_state_overrides.remove(&arm_key);
            self.client.clear_live_node_override(&state_target, prop);
            for prefix in ["num", "str", "hex", "slider", "color", "font_custom"] {
                self.client
                    .cancel_debounced_commit(&format!("{prefix}:{state_target}:{prop}"));
            }
            for prefix in ["lit_color", "detach_color"] {
                let key = format!("{prefix}:{state_target}:{prop}");
                self.inspector_ui.expanded_color_pickers.remove(&key);
                self.inspector_ui.color_last_synced_hex.remove(&key);
            }
            let menu_key = format!("{state_target}:{prop}");
            if self.inspector_ui.font_menu_open_key.as_deref() == Some(menu_key.as_str()) {
                self.inspector_ui.font_menu_open_key = None;
            }
            if self.inspector_ui.weight_menu_open_key.as_deref() == Some(menu_key.as_str()) {
                self.inspector_ui.weight_menu_open_key = None;
            }
            if self.inspector_ui.icon_menu_open_key.as_deref() == Some(menu_key.as_str()) {
                self.inspector_ui.icon_menu_open_key = None;
            }
            if prop == "style"
                && self.inspector_ui.style_menu_open_key.as_deref() == Some(state_target.as_str())
            {
                self.inspector_ui.style_menu_open_key = None;
            }
            let is_persisted = self
                .client
                .committed_node_prop(&state_target, prop)
                .is_some_and(|p| {
                    !matches!(
                        &p.provenance,
                        PropProvenance::Token { category, .. } if category == "style"
                    )
                });
            if is_persisted {
                self.send_commit_ops(vec![RewriteOp::RemoveNodeProp {
                    node_id: state_target,
                    prop: prop.to_string(),
                }]);
            }
        }
    }

    pub(super) fn delete_node(
        &mut self,
        node_id: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.client.is_comparing_variants()
            || self.client.hover_preview_target.is_some()
            || !self.client.can_delete_node(&node_id)
        {
            return false;
        }
        self.context_menu = None;
        self.inline_text_edit = None;
        self.client.cancel_pending_debounced_commits();
        self.open_select_id = None;
        self.open_date_picker = None;
        self.hovered_canvas_node = None;
        self.hovered_spacing_handle = None;
        self.inspector_ui.armed_state_overrides.clear();
        self.inspector_ui.state_prop_menu_open = false;
        let removes_selected = self
            .client
            .selected_node_id
            .as_deref()
            .is_some_and(|sel| self.client.node_contains_id(&node_id, sel));
        if removes_selected {
            self.select_node(None, None, None);
        }
        if let Some(window) = window {
            window.focus(&self.focus_handle);
        }
        self.send_commit_ops(vec![RewriteOp::Remove {
            target: refinel_core::RemoveTarget::Node,
            name: node_id,
            screen_name: None,
            category: None,
            shared: false,
        }]);
        cx.notify();
        true
    }

    pub(super) fn decompose_node(
        &mut self,
        node_id: String,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(op) = self.client.decompose_node(&node_id) else {
            return false;
        };
        self.context_menu = None;
        self.inline_text_edit = None;
        self.client.cancel_pending_debounced_commits();
        self.open_select_id = None;
        self.open_date_picker = None;
        self.hovered_canvas_node = None;
        self.hovered_spacing_handle = None;
        self.inspector_ui.armed_state_overrides.clear();
        self.inspector_ui.state_prop_menu_open = false;
        let editable_id = self.client.resolve_editable_node_id(&node_id);
        let selected_inside = self
            .client
            .selected_node_id
            .as_deref()
            .is_some_and(|sel| sel != node_id && self.client.node_contains_id(&node_id, sel));
        if selected_inside {
            self.select_node(Some(editable_id), None, None);
        }
        if let Some(window) = window {
            window.focus(&self.focus_handle);
        }
        self.send_commit_ops(vec![op]);
        cx.notify();
        true
    }

    pub(super) fn action_delete_selected_node(
        &mut self,
        _: &DeleteSelectedNode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.client.is_edit_mode()
            || !self.focus_handle.is_focused(window)
            || self.inline_text_edit.is_some()
            || self.context_menu.is_some()
            || self.client.ai_settings_open
            || self.client.is_comparing_variants()
            || self.client.hover_preview_target.is_some()
        {
            return;
        }
        let Some(node_id) = self.client.selected_node_id.clone() else {
            return;
        };
        let _ = self.delete_node(node_id, Some(window), cx);
    }

    pub(super) fn action_close_active_tab(
        &mut self,
        _: &CloseActiveTab,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.client.active_tab_index > 0 {
            let idx = self.client.active_tab_index;
            self.close_workspace_tab(idx, cx);
        }
    }

    pub(super) fn action_escape(
        &mut self,
        _: &StudioEscape,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inline_text_edit.is_some() {
            self.finish_inline_text_edit(cx);
            window.focus(&self.focus_handle);
        } else if self.viewport_menu_open {
            self.viewport_menu_open = false;
            window.focus(&self.focus_handle);
        } else if self.client.hover_preview_target.is_some() || self.hovered_drawer_row.is_some() {
            self.clear_left_drawer_hover();
        } else if self.context_menu.is_some() {
            self.context_menu = None;
        } else if self.inspector_ui.font_menu_open_key.is_some() {
            self.inspector_ui.font_menu_open_key = None;
            self.inspector_ui
                .font_drawer_scroll
                .set_offset(point(px(0.0), px(0.0)));
            window.focus(&self.focus_handle);
        } else if self.inspector_ui.icon_menu_open_key.is_some() {
            self.inspector_ui.icon_menu_open_key = None;
            self.inspector_ui
                .icon_drawer_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.icon_search_draft.clear();
            self.icon_search_query.clear();
            self.icon_search_input
                .update(cx, |inp, cx| inp.set_text("", cx));
            window.focus(&self.focus_handle);
        } else if self.inspector_ui.style_menu_open_key.is_some() {
            self.inspector_ui.style_menu_open_key = None;
            self.inspector_ui
                .style_drawer_scroll
                .set_offset(point(px(0.0), px(0.0)));
            self.style_search_draft.clear();
            self.style_search_query.clear();
            self.style_search_input
                .update(cx, |inp, cx| inp.set_text("", cx));
            window.focus(&self.focus_handle);
        } else if self.inspector_ui.theme_token_menu_open.is_some() {
            self.inspector_ui.theme_token_menu_open = None;
            self.inspector_ui
                .theme_token_drawer_scroll
                .set_offset(point(px(0.0), px(0.0)));
            window.focus(&self.focus_handle);
        } else if self.inspector_ui.trigger_target_menu_open_key.is_some() {
            self.close_trigger_target_menu(cx);
            window.focus(&self.focus_handle);
        } else if self.client.left_drawer != LeftDrawerKind::None {
            self.set_left_drawer(LeftDrawerKind::None, Some(window), cx);
        } else if self.client.ai_settings_open {
            self.flush_pending_ai_settings_save(cx);
            self.clear_api_key_draft_input(cx);
            self.client.ai_settings_open = false;
        } else if !self.client.is_edit_mode()
            && !self.client.is_comparing_variants()
            && let Some(dismiss) = self.client.canvas_snapshot().and_then(|snap| {
                canvas_view::open_overlay_escape_dismiss_action(&snap.tree, &self.client, true)
            })
        {
            if let Some(state_name) = dismiss.state_name {
                self.backend.send(ClientMessage::SetState {
                    name: state_name,
                    value: RuntimeValue::Bool(false),
                });
            }
            if let Some((action, args)) = dismiss.on_dismiss {
                self.backend
                    .send(ClientMessage::InvokeAction { action, args });
            }
        } else if self.client.selected_node_id.is_some() {
            self.select_node(None, None, None);
        }
        cx.notify();
    }

    pub(super) fn action_quit(
        &mut self,
        _: &StudioQuit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flush_all_pending_saves(Some(window), Some(cx));
        cx.quit();
    }

    pub(super) fn prepare_for_restart(&mut self, window: &Window, cx: &mut Context<Self>) {
        let pending = self.client.drain_all_debounced_commits();
        for ops in pending {
            self.send_commit_ops(ops);
        }
        self.flush_all_pending_saves(Some(window), Some(cx));
        self.backend.flush_edits_blocking(Duration::from_secs(5));
    }

    pub(super) fn dev_studio_build_status_is_failed(&self) -> bool {
        let Some(path) = dev_studio_status_file() else {
            return false;
        };
        std::fs::read_to_string(path).is_ok_and(|status| status.trim() == "failed")
    }

    pub(super) fn request_dev_studio_restart(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(supervisor_pid) = dev_studio_supervisor_pid() else {
            self.client
                .show_toast("再起動は開発用ランチャーから起動したときに使えます");
            cx.notify();
            return false;
        };
        self.dev_studio_build_watch = None;
        self.prepare_for_restart(window, cx);
        let status_file = dev_studio_status_file();
        if let Some(path) = &status_file {
            // Remove any result left over from a previous build so the watcher only reacts
            // to the outcome of this request. Clear it before signaling the supervisor.
            let _ = std::fs::remove_file(path);
        }
        let sent = std::process::Command::new("kill")
            .arg("-USR1")
            .arg(supervisor_pid.to_string())
            .status()
            .is_ok_and(|status| status.success());
        if sent {
            if status_file.is_some() {
                self.dev_studio_build_watch = Some(Instant::now() + Duration::from_millis(150));
            }
            self.client.show_toast("再ビルドしています…");
        } else {
            self.client
                .show_toast("再ビルドをランチャーに通知できませんでした");
        }
        cx.notify();
        sent
    }

    pub(super) fn action_restart(
        &mut self,
        _: &StudioRestart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.request_dev_studio_restart(window, cx);
    }

    pub(super) fn context_menu_layout(
        &self,
        menu: &ContextMenuState,
        canvas_origin_x: f32,
        canvas_w: f32,
        canvas_h: f32,
    ) -> ContextMenuLayout {
        let component_to_edit = self
            .client
            .snapshot
            .as_ref()
            .and_then(|s| s.tree.find_by_id(&menu.node_id))
            .and_then(|n| n.component_name.as_deref())
            .filter(|name| *name != "__slot" && self.client.active_component_name() != Some(*name))
            .map(ToOwned::to_owned);
        let can_decompose = self.client.can_decompose_node(&menu.node_id);
        let can_delete = !self.client.is_comparing_variants()
            && self.client.hover_preview_target.is_none()
            && self.client.can_delete_node(&menu.node_id);
        let menu_w = 200.0_f32;
        let button_count = 1
            + usize::from(component_to_edit.is_some())
            + usize::from(can_decompose)
            + usize::from(can_delete);
        let menu_h = 34.0_f32 + (button_count as f32) * 32.0;
        let local_x = f32::from(menu.position.x) - canvas_origin_x;
        let x = local_x.clamp(12.0, (canvas_w - menu_w - 12.0).max(12.0));
        let y = f32::from(menu.position.y).clamp(52.0, (canvas_h - menu_h - 12.0).max(52.0));
        ContextMenuLayout {
            x,
            y,
            menu_w,
            component_to_edit,
            can_decompose,
            can_delete,
        }
    }

    pub(super) fn render_context_menu(
        &self,
        menu: &ContextMenuState,
        theme: &ResolvedTheme,
        canvas_origin_x: f32,
        canvas_w: f32,
        canvas_h: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let layout = self.context_menu_layout(menu, canvas_origin_x, canvas_w, canvas_h);
        let nid = menu.node_id.clone();
        let decompose_nid = menu.node_id.clone();
        let del_nid = menu.node_id.clone();

        let mut popup = div()
            .id("refinel_context_menu")
            .absolute()
            .left(px(layout.x))
            .top(px(layout.y))
            .w(px(layout.menu_w))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(6.0))
            .rounded(px(12.0))
            .bg(theme.popover_surface)
            .shadow(theme.popover_shadows())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .h(px(22.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child(self.client.display_label_for_node_id(&menu.node_id)),
                    ),
            )
            .child(
                div()
                    .id("ctx_edit_element")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.accent)
                    .hover(|s| s.bg(theme.accent_hover))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.on_accent)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.context_menu = None;
                            this.client.is_pinned_edit_mode = true;
                            window.focus(&this.focus_handle);
                            this.select_node(Some(nid.clone()), None, None);
                            cx.notify();
                        }),
                    )
                    .child(lucide_icon(Icon::Edit, 12.5, theme.on_accent))
                    .child("この要素を編集"),
            );

        if let Some(comp_name) = layout.component_to_edit {
            let open_name = comp_name.clone();
            popup = popup.child(
                div()
                    .id("ctx_edit_component")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.control_fill)
                    .hover(|s| s.bg(theme.control_hover))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.open_workspace_tab(
                                refinel_server::EditTarget::Component {
                                    name: open_name.clone(),
                                },
                                cx,
                            );
                        }),
                    )
                    .child(crate::icons::catalog_icon("component", 12.5, theme.accent))
                    .child(format!("{comp_name} を編集")),
            );
        }

        if layout.can_decompose {
            popup = popup.child(
                div()
                    .id("ctx_decompose_element")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.control_fill)
                    .hover(|s| s.bg(theme.control_hover))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.decompose_node(decompose_nid.clone(), Some(window), cx);
                        }),
                    )
                    .child(lucide_icon(Icon::NodeBox, 12.5, theme.text_primary))
                    .child("プリミティブに分解"),
            );
        }

        if layout.can_delete {
            popup = popup.child(
                div()
                    .id("ctx_delete_element")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .w_full()
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.control_fill)
                    .hover(|s| s.bg(theme.control_hover))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.status_red)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.delete_node(del_nid.clone(), Some(window), cx);
                        }),
                    )
                    .child(lucide_icon(Icon::Trash, 12.5, theme.status_red))
                    .child("この要素を削除"),
            );
        }

        popup
    }

    pub(super) fn render_workspace_tab_bar(
        &self,
        theme: &ResolvedTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut bar = div()
            .id("refinel_workspace_tab_bar")
            .w_full()
            .h(px(38.0))
            .flex_shrink_0()
            .px(px(10.0))
            .bg(theme.side_panel_surface)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        for (idx, tab) in self.client.open_tabs.iter().enumerate() {
            let active = idx == self.client.active_tab_index;
            let icon_name = if tab.target.is_component() {
                "component"
            } else {
                "monitor"
            };
            let icon_color = if active {
                if tab.target.is_component() {
                    theme.accent
                } else {
                    theme.text_primary
                }
            } else {
                theme.text_tertiary
            };

            let mut item = div()
                .id(SharedString::from(format!("workspace_tab:{idx}")))
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .when(active, |el| el.bg(theme.card_surface))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _window, cx| {
                        cx.stop_propagation();
                        this.switch_workspace_tab(idx, cx);
                    }),
                )
                .child(crate::icons::catalog_icon(icon_name, 12.5, icon_color))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .whitespace_nowrap()
                        .child(tab.target.name().to_string()),
                );

            if idx > 0 {
                item = item.child(
                    div()
                        .id(SharedString::from(format!("workspace_tab_close:{idx}")))
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _window, cx| {
                                cx.stop_propagation();
                                this.close_workspace_tab(idx, cx);
                            }),
                        )
                        .child(lucide_icon(Icon::CloseX, 10.0, theme.text_tertiary)),
                );
            }

            bar = bar.child(item);
        }

        bar
    }
}

#[cfg(test)]
mod context_menu_tests {
    use super::ContextMenuLayout;

    #[test]
    fn context_menu_layout_offsets_shift_for_component_and_decompose_rows() {
        let base = ContextMenuLayout {
            x: 10.0,
            y: 52.0,
            menu_w: 200.0,
            component_to_edit: None,
            can_decompose: false,
            can_delete: true,
        };
        assert_eq!(base.decompose_offset_y(), 78.0);
        assert_eq!(base.delete_offset_y(), 78.0);

        let with_decompose = ContextMenuLayout {
            can_decompose: true,
            ..base.clone()
        };
        assert_eq!(with_decompose.decompose_offset_y(), 78.0);
        assert_eq!(with_decompose.delete_offset_y(), 110.0);

        let with_comp_only = ContextMenuLayout {
            component_to_edit: Some("Card".to_string()),
            can_decompose: false,
            ..base
        };
        assert_eq!(with_comp_only.decompose_offset_y(), 110.0);
        assert_eq!(with_comp_only.delete_offset_y(), 110.0);

        let with_both = ContextMenuLayout {
            can_decompose: true,
            ..with_comp_only
        };
        assert_eq!(with_both.decompose_offset_y(), 110.0);
        assert_eq!(with_both.delete_offset_y(), 142.0);
    }
}
