use refinel_core::ast::{
    ActionDecl, App, LiteralValue, PropValue, Screen, ScreenHookDecl, Stmt, ValueType, ViewKind,
    ViewNode,
};
use refinel_core::{
    CompileError, ScrollAxis, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR, infer_expr_type,
    screen_uses_viewport, topo_sort_deriveds,
};
use std::collections::HashMap;
use std::fmt::Write as _;

use super::ast::{
    ComposeArgValue, ComposeBodyItem, ComposeDep, ComposeLambda, ComposeModChain, ComposeNode,
    KotlinExpr, KotlinStmt, KotlinTemplatePart,
};
use super::expr::*;
use super::modifiers::*;
use super::pipeline::{lower_view_node, lower_view_node_inner};
use super::runtime_files::*;
use super::usage::*;

pub(crate) struct ScreenCtx<'a> {
    pub(crate) app: &'a App,
    pub(crate) emit: EmitCtx<'a>,
    pub(crate) state_types: HashMap<&'a str, ValueType>,
    pub(crate) actions: HashMap<&'a str, &'a ActionDecl>,
}

pub(crate) fn emit_screen_file(
    app: &App,
    screen: &Screen,
    screen_fn_name: &str,
    use_app_store: bool,
) -> Result<String, CompileError> {
    let mut state_types: HashMap<&str, ValueType> = HashMap::new();
    for st in &app.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    for d in &app.derived {
        state_types.insert(d.name.as_str(), d.ty.clone());
    }
    for param in &screen.params {
        state_types.insert(param.name.as_str(), param.ty.clone());
    }
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    for d in &screen.derived {
        state_types.insert(d.name.as_str(), d.ty.clone());
    }
    state_types
        .entry(VIEWPORT_WIDTH_VAR)
        .or_insert(ValueType::Float);
    state_types
        .entry(VIEWPORT_HEIGHT_VAR)
        .or_insert(ValueType::Float);
    let mut actions: HashMap<&str, &ActionDecl> =
        app.actions.iter().map(|a| (a.name.as_str(), a)).collect();
    for a in &screen.actions {
        actions.insert(a.name.as_str(), a);
    }

    let uses_viewport = screen_uses_viewport(screen);
    let has_on_appear = !screen.on_appear.is_empty();
    let has_on_disappear = !screen.on_disappear.is_empty();
    let has_on_change = !screen.on_change.is_empty();
    let has_lifecycle_hooks = has_on_appear || has_on_disappear;
    let has_async_disappear = screen.on_disappear.iter().any(|hook| {
        actions
            .get(hook.action.as_str())
            .copied()
            .is_some_and(action_is_async)
    });

    let mut usage = ScreenUsage {
        has_async_action: screen.actions.iter().any(action_is_async)
            || app.actions.iter().any(action_is_async),
        has_capabilities: !app.capabilities.is_empty(),
        has_animation_trigger: screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view),
        has_viewport: uses_viewport,
        has_on_appear,
        has_on_disappear,
        has_on_change,
        has_async_disappear,
        ..ScreenUsage::default()
    };
    collect_tap_trigger_targets(&screen.view, &mut usage.tap_trigger_targets);
    collect_root_safe_area_usage(&screen.view, &mut usage);
    let interaction_targets = refinel_core::collect_view_interaction_targets(&screen.view);
    usage.has_hover_query = !interaction_targets.hovered.is_empty();
    usage.has_press_query = !interaction_targets.pressed.is_empty();
    usage.has_focus_query = !interaction_targets.focused.is_empty();
    if refinel_core::view_has_animation_trigger_event(&screen.view, "submit") {
        usage.has_text_field_submit = true;
    }

    let ctx = ScreenCtx {
        app,
        emit: EmitCtx::new(app, Some(screen)),
        state_types,
        actions,
    };

    let mut hoisted_sheets = Vec::new();
    let mut hoisted_dialogs = Vec::new();
    collect_screen_overlays(&screen.view, &mut hoisted_sheets, &mut hoisted_dialogs);

    // Lower UI AST first so imports and `@OptIn` flags derive directly from emitted ComposeNodes.
    let root_node = lower_view_node(
        &ctx,
        &screen.view,
        &ctx.state_types,
        None,
        true,
        None,
        false,
        false,
    )?;
    let mut sheet_nodes = Vec::with_capacity(hoisted_sheets.len());
    for sheet_node in &hoisted_sheets {
        let sheet_norm = refinel_core::view_ir::NormalizedNode::from_view_node(sheet_node, false);
        if let refinel_core::view_ir::ViewIrKind::Sheet(sir) = &sheet_norm.kind {
            sheet_nodes.push(
                crate::components::overlays::SheetComponent::lower_compose_sheet(
                    sir,
                    &sheet_norm,
                    &ctx,
                    &ctx.state_types,
                )?,
            );
        }
    }
    let mut dialog_nodes = Vec::with_capacity(hoisted_dialogs.len());
    for dialog_node in &hoisted_dialogs {
        let dialog_norm = refinel_core::view_ir::NormalizedNode::from_view_node(dialog_node, false);
        if let refinel_core::view_ir::ViewIrKind::Dialog(dir) = &dialog_norm.kind {
            dialog_nodes.push(
                crate::components::overlays::DialogComponent::lower_compose_dialog(
                    dir,
                    &dialog_norm,
                    &ctx,
                    &ctx.state_types,
                )?,
            );
        }
    }
    root_node.collect_usage(&mut usage);
    for sn in &sheet_nodes {
        sn.collect_usage(&mut usage);
    }
    for dn in &dialog_nodes {
        dn.collect_usage(&mut usage);
    }

    let mut out = String::new();
    emit_screen_imports(&mut out, app, screen, &usage, use_app_store);

    if !screen.functions.is_empty() {
        out.push('\n');
        for func in &screen.functions {
            emit_kotlin_pure_fn(&mut out, func, &ctx.emit, "", "private ")?;
        }
    }

    out.push('\n');
    let mut opt_ins = Vec::new();
    if usage.has_date_picker || usage.has_sheet || usage.has_pull_refresh {
        opt_ins.push("ExperimentalMaterial3Api::class");
    }
    if usage.has_combined_clickable {
        opt_ins.push("ExperimentalFoundationApi::class");
    }
    if usage.has_flow_row || usage.has_flow_column {
        opt_ins.push("ExperimentalLayoutApi::class");
    }
    if !opt_ins.is_empty() {
        let _ = writeln!(out, "@OptIn({})", opt_ins.join(", "));
    }
    out.push_str("@Composable\n");
    if use_app_store {
        let mut fn_params = vec!["__refinelStore: RefinelAppStore".to_string()];
        for param in &screen.params {
            fn_params.push(format!(
                "{}: {}",
                kotlin_ident(&param.name),
                kotlin_type(&param.ty)
            ));
        }
        if has_lifecycle_hooks {
            fn_params.push("isActive: Boolean = true".to_string());
        }
        let _ = writeln!(out, "fun {screen_fn_name}({}) {{", fn_params.join(", "));
    } else {
        let _ = writeln!(out, "fun {screen_fn_name}() {{");
    }

    if usage.has_capabilities {
        out.push_str("    val context = LocalContext.current\n");
    }
    if usage.has_link {
        out.push_str("    val __uriHandler = LocalUriHandler.current\n");
    }
    if usage.has_async_action {
        out.push_str("    val coroutineScope = rememberCoroutineScope()\n");
    }
    if usage.has_animation_trigger {
        out.push_str(
            "    val __refinelAnimTicks = remember { mutableStateMapOf<String, Int>() }\n",
        );
    }
    if usage.has_hover_query {
        out.push_str(
            "    val __refinelHovered = remember { mutableStateMapOf<String, Boolean>() }\n",
        );
    }
    if usage.has_press_query {
        out.push_str(
            "    val __refinelPressed = remember { mutableStateMapOf<String, Boolean>() }\n",
        );
    }
    if usage.has_focus_query {
        out.push_str("    var __refinelFocused by remember { mutableStateOf<String?>(null) }\n");
    }

    if use_app_store {
        for st in &app.states {
            let ident = kotlin_ident(&st.name);
            let _ = writeln!(out, "    var {ident} by __refinelStore.{ident}State");
        }
    }

    let mut init_env: HashMap<&str, ValueType> = HashMap::new();
    for st in &app.states {
        init_env.insert(st.name.as_str(), st.ty.clone());
    }
    for d in &app.derived {
        init_env.insert(d.name.as_str(), d.ty.clone());
    }
    for param in &screen.params {
        init_env.insert(param.name.as_str(), param.ty.clone());
    }
    for st in &screen.states {
        let ident = kotlin_ident(&st.name);
        let ty = kotlin_type(&st.ty);
        let init_code = emit_expr_coerced(&st.init, &init_env, Some(&st.ty), &ctx.emit)?.render();
        let _ = writeln!(
            out,
            "    var {ident} by remember {{ mutableStateOf<{ty}>({init_code}) }}"
        );
    }

    if !screen.derived.is_empty() {
        let order = topo_sort_deriveds(&screen.derived).map_err(|cycle| {
            CompileError::Internal(format!(
                "cyclic screen derived state in '{}': {}",
                screen.name,
                cycle.join(" -> ")
            ))
        })?;
        for idx in order {
            let d = &screen.derived[idx];
            let raw_ident = kotlin_raw_ident(&d.name);
            let ty = kotlin_type(&d.ty);
            let expr_code =
                emit_expr_coerced(&d.expr, &ctx.state_types, Some(&d.ty), &ctx.emit)?.render();
            let _ = writeln!(out, "    fun __derived_{raw_ident}(): {ty} = {expr_code}");
        }
    }

    if usage.has_capabilities
        || usage.has_link
        || usage.has_async_action
        || !screen.states.is_empty()
        || !screen.derived.is_empty()
        || (use_app_store && !app.states.is_empty())
        || usage.has_animation_trigger
        || usage.has_hover_query
        || usage.has_press_query
        || usage.has_focus_query
    {
        out.push('\n');
    }

    let action_decls = screen
        .actions
        .iter()
        .map(|a| lower_action_fn(a, &ctx.state_types, &ctx.emit))
        .collect::<Result<Vec<_>, _>>()?;
    let hook_items = if has_lifecycle_hooks || has_on_change {
        lower_compose_lifecycle_effects(screen, use_app_store, usage.has_async_disappear, &ctx)?
    } else {
        vec![]
    };

    if uses_viewport {
        let mut fill_max = ComposeModChain::new();
        fill_max.push_expr_call("fillMaxSize", vec![]);
        let mut body = vec![
            ComposeBodyItem::stmt(KotlinStmt::val(
                "refinelViewportWidth",
                KotlinExpr::sym("maxWidth.value").method("toDouble", vec![]),
            )),
            ComposeBodyItem::stmt(KotlinStmt::val(
                "refinelViewportHeight",
                KotlinExpr::sym("maxHeight.value").method("toDouble", vec![]),
            )),
        ];
        for decl in action_decls {
            body.push(ComposeBodyItem::stmt(decl));
        }
        body.extend(hook_items);
        body.push(ComposeBodyItem::Node(root_node));
        for sn in sheet_nodes {
            body.push(ComposeBodyItem::Node(sn));
        }
        for dn in dialog_nodes {
            body.push(ComposeBodyItem::Node(dn));
        }
        ComposeNode::Call {
            callee: "BoxWithConstraints".to_string(),
            args: vec![(Some("modifier"), ComposeArgValue::Mod(fill_max))],
            single_line: true,
            trailing_param: None,
            body: Some(body),
            deps: vec![],
        }
        .render(&mut out, 1);
    } else {
        for decl in action_decls {
            decl.render(&mut out, 1);
            out.push('\n');
        }
        if !hook_items.is_empty() {
            for item in hook_items {
                item.render(&mut out, 1);
            }
            out.push('\n');
        }
        root_node.render(&mut out, 1);
        for sn in &sheet_nodes {
            sn.render(&mut out, 1);
        }
        for dn in &dialog_nodes {
            dn.render(&mut out, 1);
        }
    }
    out.push_str("}\n");

    Ok(out)
}

pub(crate) fn emit_screen_imports(
    out: &mut String,
    app: &App,
    screen: &Screen,
    usage: &ScreenUsage,
    use_app_store: bool,
) {
    if usage.has_custom_font {
        out.push_str("import android.graphics.Typeface\n");
    }
    if usage.has_animated_content {
        out.push_str("import androidx.compose.animation.AnimatedContent\n");
    }
    if usage.has_animated_visibility || usage.has_disclosure {
        out.push_str("import androidx.compose.animation.AnimatedVisibility\n");
    }
    if usage.has_transition_color {
        out.push_str("import androidx.compose.animation.animateColorAsState\n");
    }
    if usage.has_transition || usage.has_disclosure || usage.has_transition_easing {
        out.push_str("import androidx.compose.animation.core.CubicBezierEasing\n");
    }
    if usage.has_transition_dp {
        out.push_str("import androidx.compose.animation.core.animateDpAsState\n");
    }
    if usage.has_transition_float {
        out.push_str("import androidx.compose.animation.core.animateFloatAsState\n");
    }
    if usage.has_transition || usage.has_disclosure || usage.has_transition_easing {
        out.push_str("import androidx.compose.animation.core.tween\n");
    }
    if usage.has_disclosure {
        out.push_str("import androidx.compose.animation.expandVertically\n");
    }
    if usage.has_transition_fade || usage.has_disclosure {
        out.push_str("import androidx.compose.animation.fadeIn\n");
        out.push_str("import androidx.compose.animation.fadeOut\n");
    }
    if usage.has_transition_scale {
        out.push_str("import androidx.compose.animation.scaleIn\n");
        out.push_str("import androidx.compose.animation.scaleOut\n");
    }
    if usage.has_disclosure {
        out.push_str("import androidx.compose.animation.shrinkVertically\n");
    }
    if usage.has_transition_slide_h {
        out.push_str("import androidx.compose.animation.slideInHorizontally\n");
        out.push_str("import androidx.compose.animation.slideOutHorizontally\n");
    }
    if usage.has_transition_slide_v {
        out.push_str("import androidx.compose.animation.slideInVertically\n");
        out.push_str("import androidx.compose.animation.slideOutVertically\n");
    }
    if usage.has_animated_content {
        out.push_str("import androidx.compose.animation.togetherWith\n");
    }
    if usage.has_combined_clickable {
        out.push_str("import androidx.compose.foundation.ExperimentalFoundationApi\n");
    }
    out.push_str("import androidx.compose.foundation.background\n");
    out.push_str("import androidx.compose.foundation.border\n");
    if usage.has_clickable {
        out.push_str("import androidx.compose.foundation.clickable\n");
    }
    if usage.has_combined_clickable {
        out.push_str("import androidx.compose.foundation.combinedClickable\n");
    }
    if usage.has_v_scroll || usage.has_h_scroll {
        out.push_str("import androidx.compose.foundation.rememberScrollState\n");
    }
    if usage.has_v_scroll {
        out.push_str("import androidx.compose.foundation.verticalScroll\n");
    }
    if usage.has_h_scroll {
        out.push_str("import androidx.compose.foundation.horizontalScroll\n");
    }
    if usage.has_column
        || usage.has_row
        || usage.has_flow_row
        || usage.has_flow_column
        || usage.has_lazy_column
        || usage.has_lazy_row
    {
        out.push_str("import androidx.compose.foundation.layout.Arrangement\n");
    }
    if usage.has_box {
        out.push_str("import androidx.compose.foundation.layout.Box\n");
    }
    if usage.has_viewport {
        out.push_str("import androidx.compose.foundation.layout.BoxWithConstraints\n");
    }
    if usage.has_column {
        out.push_str("import androidx.compose.foundation.layout.Column\n");
    }
    if usage.has_flow_row || usage.has_flow_column {
        out.push_str("import androidx.compose.foundation.layout.ExperimentalLayoutApi\n");
    }
    if usage.has_flow_row {
        out.push_str("import androidx.compose.foundation.layout.FlowRow\n");
    }
    if usage.has_flow_column {
        out.push_str("import androidx.compose.foundation.layout.FlowColumn\n");
    }
    if usage.has_row {
        out.push_str("import androidx.compose.foundation.layout.Row\n");
    }
    if usage.has_spacer {
        out.push_str("import androidx.compose.foundation.layout.Spacer\n");
    }
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.WindowInsets\n");
        out.push_str("import androidx.compose.foundation.layout.WindowInsetsSides\n");
    }
    out.push_str("import androidx.compose.foundation.layout.fillMaxHeight\n");
    out.push_str("import androidx.compose.foundation.layout.fillMaxSize\n");
    out.push_str("import androidx.compose.foundation.layout.fillMaxWidth\n");
    out.push_str("import androidx.compose.foundation.layout.height\n");
    if usage.has_offset {
        out.push_str("import androidx.compose.foundation.layout.offset\n");
    }
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.only\n");
    }
    out.push_str("import androidx.compose.foundation.layout.padding\n");
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.safeDrawing\n");
    }
    if usage.has_safe_drawing_padding {
        out.push_str("import androidx.compose.foundation.layout.safeDrawingPadding\n");
    }
    if usage.has_size_modifier || !usage.used_icons.is_empty() {
        out.push_str("import androidx.compose.foundation.layout.size\n");
    }
    out.push_str("import androidx.compose.foundation.layout.width\n");
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.windowInsetsPadding\n");
    }
    if usage.has_width_in {
        out.push_str("import androidx.compose.foundation.layout.widthIn\n");
    }
    if usage.has_height_in {
        out.push_str("import androidx.compose.foundation.layout.heightIn\n");
    }
    if usage.has_aspect_ratio {
        out.push_str("import androidx.compose.foundation.layout.aspectRatio\n");
    }
    if usage.has_lazy_column {
        out.push_str("import androidx.compose.foundation.lazy.LazyColumn\n");
    }
    if usage.has_lazy_row {
        out.push_str("import androidx.compose.foundation.lazy.LazyRow\n");
    }
    if usage.has_lazy_items {
        out.push_str("import androidx.compose.foundation.lazy.items\n");
    }
    if usage.has_lazy_items_indexed {
        out.push_str("import androidx.compose.foundation.lazy.itemsIndexed\n");
    }
    if usage.has_width_in || usage.has_height_in {
        out.push_str("import androidx.compose.ui.unit.Dp\n");
    }
    if usage.has_radio_group {
        out.push_str("import androidx.compose.foundation.selection.selectable\n");
        out.push_str("import androidx.compose.foundation.selection.selectableGroup\n");
    }
    out.push_str("import androidx.compose.foundation.shape.RoundedCornerShape\n");
    if usage.has_basic_text {
        out.push_str("import androidx.compose.foundation.text.BasicText\n");
    }
    if usage.has_text_field {
        out.push_str("import androidx.compose.foundation.text.BasicTextField\n");
    }
    if usage.has_text_field_submit {
        out.push_str("import androidx.compose.foundation.text.KeyboardActions\n");
    }
    if usage.has_text_field_submit || usage.has_ime_action || usage.has_keyboard_type {
        out.push_str("import androidx.compose.foundation.text.KeyboardOptions\n");
    }
    if usage.has_password_field {
        out.push_str("import androidx.compose.ui.text.input.PasswordVisualTransformation\n");
    }
    if usage.has_alert {
        out.push_str("import androidx.compose.material3.AlertDialog\n");
    }
    if usage.has_checkbox {
        out.push_str("import androidx.compose.material3.Checkbox\n");
        if usage.has_checkbox_accent {
            out.push_str("import androidx.compose.material3.CheckboxDefaults\n");
        }
    }
    if usage.has_spinner {
        out.push_str("import androidx.compose.material3.CircularProgressIndicator\n");
    }
    if usage.has_date_picker {
        out.push_str("import androidx.compose.material3.DatePicker\n");
        if usage.has_date_picker_accent {
            out.push_str("import androidx.compose.material3.DatePickerDefaults\n");
        }
        out.push_str("import androidx.compose.material3.DatePickerDialog\n");
        if usage.has_date_picker_bounds {
            out.push_str("import androidx.compose.material3.SelectableDates\n");
        }
        out.push_str("import androidx.compose.material3.rememberDatePickerState\n");
    }
    if usage.has_date_picker || usage.has_sheet || usage.has_pull_refresh {
        out.push_str("import androidx.compose.material3.ExperimentalMaterial3Api\n");
    }
    if usage.has_sheet {
        out.push_str("import androidx.compose.material3.ModalBottomSheet\n");
        out.push_str("import androidx.compose.material3.rememberModalBottomSheetState\n");
    }
    if usage.has_pull_refresh {
        out.push_str("import androidx.compose.material3.pulltorefresh.PullToRefreshBox\n");
    }
    if usage.has_select {
        out.push_str("import androidx.compose.material3.DropdownMenu\n");
        out.push_str("import androidx.compose.material3.DropdownMenuItem\n");
    }
    if usage.has_progress {
        out.push_str("import androidx.compose.material3.LinearProgressIndicator\n");
    }
    if usage.has_tabs_bottom {
        out.push_str("import androidx.compose.material3.NavigationBar\n");
        out.push_str("import androidx.compose.material3.NavigationBarItem\n");
        if usage.has_tabs_accent {
            out.push_str("import androidx.compose.material3.NavigationBarItemDefaults\n");
        }
    }
    if usage.has_radio_group {
        out.push_str("import androidx.compose.material3.RadioButton\n");
        if usage.has_radio_group_accent {
            out.push_str("import androidx.compose.material3.RadioButtonDefaults\n");
        }
    }
    if usage.has_segmented {
        out.push_str("import androidx.compose.material3.SegmentedButton\n");
        out.push_str("import androidx.compose.material3.SegmentedButtonDefaults\n");
        out.push_str("import androidx.compose.material3.SingleChoiceSegmentedButtonRow\n");
    }
    if usage.has_tabs_top {
        out.push_str("import androidx.compose.material3.Tab\n");
        out.push_str("import androidx.compose.material3.TabRow\n");
        if usage.has_tabs_accent {
            out.push_str("import androidx.compose.material3.TabRowDefaults\n");
            out.push_str("import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset\n");
        }
    }
    if usage.has_slider {
        out.push_str("import androidx.compose.material3.Slider\n");
        if usage.has_slider_accent {
            out.push_str("import androidx.compose.material3.SliderDefaults\n");
        }
    }
    if usage.has_switch {
        out.push_str("import androidx.compose.material3.Switch\n");
        if usage.has_switch_accent {
            out.push_str("import androidx.compose.material3.SwitchDefaults\n");
        }
    }
    if usage.has_alert || usage.has_date_picker {
        out.push_str("import androidx.compose.material3.TextButton\n");
    }
    if !usage.used_icons.is_empty() {
        out.push_str("import androidx.compose.material.icons.Icons\n");
        if usage.used_icons.contains("ArrowForward") {
            out.push_str(
                "import androidx.compose.material.icons.automirrored.rounded.ArrowForward\n",
            );
        }
        for icon in &usage.used_icons {
            if *icon != "ArrowForward" {
                let _ = writeln!(out, "import androidx.compose.material.icons.rounded.{icon}");
            }
        }
        out.push_str("import androidx.compose.material3.Icon\n");
    }
    out.push_str("import androidx.compose.runtime.Composable\n");
    if usage.has_layout_direction {
        out.push_str("import androidx.compose.runtime.CompositionLocalProvider\n");
    }
    if usage.has_on_disappear {
        out.push_str("import androidx.compose.runtime.DisposableEffect\n");
    }
    if usage.has_on_appear || usage.has_on_change {
        out.push_str("import androidx.compose.runtime.LaunchedEffect\n");
    }
    let uses_state_delegates = !screen.states.is_empty()
        || (use_app_store && !app.states.is_empty())
        || usage.has_focus_query
        || usage.has_on_change
        || usage.has_select
        || usage.has_date_picker
        || usage.has_pull_refresh;
    if uses_state_delegates {
        out.push_str("import androidx.compose.runtime.getValue\n");
    }
    if usage.has_if || usage.has_for {
        out.push_str("import androidx.compose.runtime.key\n");
    }
    let needs_mutable_state = !screen.states.is_empty()
        || usage.has_focus_query
        || usage.has_on_change
        || usage.has_select
        || usage.has_date_picker
        || usage.has_pull_refresh;
    let needs_mutable_map =
        usage.has_animation_trigger || usage.has_hover_query || usage.has_press_query;
    if needs_mutable_state {
        out.push_str("import androidx.compose.runtime.mutableStateOf\n");
    }
    if needs_mutable_map {
        out.push_str("import androidx.compose.runtime.mutableStateMapOf\n");
    }
    if needs_mutable_state || needs_mutable_map {
        out.push_str("import androidx.compose.runtime.remember\n");
    }
    if usage.has_async_action {
        out.push_str("import androidx.compose.runtime.rememberCoroutineScope\n");
    }
    if uses_state_delegates {
        out.push_str("import androidx.compose.runtime.setValue\n");
    }
    out.push_str("import androidx.compose.ui.Alignment\n");
    out.push_str("import androidx.compose.ui.Modifier\n");
    if usage.has_blur {
        out.push_str("import androidx.compose.ui.draw.blur\n");
    }
    out.push_str("import androidx.compose.ui.draw.clip\n");
    if usage.has_gradient || usage.has_radial_gradient {
        out.push_str("import androidx.compose.ui.draw.drawBehind\n");
    }
    if usage.has_edge_border || usage.has_styled_border {
        out.push_str("import androidx.compose.ui.draw.drawWithContent\n");
    }
    if usage.has_shadow {
        out.push_str("import androidx.compose.ui.draw.shadow\n");
    }
    if usage.has_focus_query {
        out.push_str("import androidx.compose.ui.focus.onFocusChanged\n");
    }
    if usage.has_gradient || usage.has_edge_border {
        out.push_str("import androidx.compose.ui.geometry.Offset\n");
    }
    if usage.has_styled_border || usage.has_circular_edge_border {
        out.push_str("import androidx.compose.ui.geometry.Size\n");
    }
    if usage.has_gradient || usage.has_radial_gradient {
        out.push_str("import androidx.compose.ui.graphics.Brush\n");
        if !usage.has_styled_border {
            out.push_str("import androidx.compose.ui.graphics.drawOutline\n");
        }
    }
    if usage.has_color_const
        || usage.has_shadow
        || usage.has_custom_shadow
        || usage.has_backdrop_blur
    {
        out.push_str("import androidx.compose.ui.graphics.Color\n");
    }
    if usage.has_styled_border {
        out.push_str("import androidx.compose.ui.graphics.PathEffect\n");
        out.push_str("import androidx.compose.ui.graphics.StrokeCap\n");
        out.push_str("import androidx.compose.ui.graphics.drawOutline\n");
        out.push_str("import androidx.compose.ui.graphics.drawscope.Stroke\n");
        out.push_str("import androidx.compose.ui.graphics.drawscope.translate\n");
    } else if usage.has_circular_edge_border {
        out.push_str("import androidx.compose.ui.graphics.StrokeCap\n");
        out.push_str("import androidx.compose.ui.graphics.drawscope.Stroke\n");
    }
    if usage.has_graphics_layer {
        out.push_str("import androidx.compose.ui.graphics.graphicsLayer\n");
    }
    if usage.has_hover_query || usage.has_press_query {
        out.push_str("import androidx.compose.ui.input.pointer.PointerEventType\n");
        out.push_str("import androidx.compose.ui.input.pointer.pointerInput\n");
    }
    if usage.has_image {
        out.push_str("import androidx.compose.ui.layout.ContentScale\n");
    }
    if usage.has_capabilities {
        out.push_str("import androidx.compose.ui.platform.LocalContext\n");
    }
    if usage.has_layout_direction || usage.has_transition_slide_h {
        out.push_str("import androidx.compose.ui.platform.LocalLayoutDirection\n");
    }
    if usage.has_link {
        out.push_str("import androidx.compose.ui.platform.LocalUriHandler\n");
    }
    out.push_str("import androidx.compose.ui.platform.testTag\n");
    if usage.has_a11y_role || usage.has_radio_group {
        out.push_str("import androidx.compose.ui.semantics.Role\n");
    }
    if usage.has_a11y_hidden {
        out.push_str("import androidx.compose.ui.semantics.clearAndSetSemantics\n");
    }
    if usage.has_a11y_label {
        out.push_str("import androidx.compose.ui.semantics.contentDescription\n");
    }
    if usage.has_a11y_heading {
        out.push_str("import androidx.compose.ui.semantics.heading\n");
    }
    if usage.has_a11y_role {
        out.push_str("import androidx.compose.ui.semantics.role\n");
    }
    if usage.has_a11y_semantics {
        out.push_str("import androidx.compose.ui.semantics.semantics\n");
    }
    if usage.has_rich_text {
        out.push_str("import androidx.compose.ui.text.SpanStyle\n");
        out.push_str("import androidx.compose.ui.text.buildAnnotatedString\n");
        out.push_str("import androidx.compose.ui.text.withStyle\n");
    }
    if usage.has_basic_text || usage.has_text_field {
        out.push_str("import androidx.compose.ui.text.TextStyle\n");
        out.push_str("import androidx.compose.ui.text.font.FontFamily\n");
        out.push_str("import androidx.compose.ui.text.font.FontWeight\n");
    }
    if usage.has_italic {
        out.push_str("import androidx.compose.ui.text.font.FontStyle\n");
    }
    if usage.has_text_field_submit || usage.has_ime_action {
        out.push_str("import androidx.compose.ui.text.input.ImeAction\n");
    }
    if usage.has_keyboard_type {
        out.push_str("import androidx.compose.ui.text.input.KeyboardType\n");
    }
    if usage.has_text_align {
        out.push_str("import androidx.compose.ui.text.style.TextAlign\n");
    }
    if usage.has_text_decoration {
        out.push_str("import androidx.compose.ui.text.style.TextDecoration\n");
    }
    if usage.has_text_overflow {
        out.push_str("import androidx.compose.ui.text.style.TextOverflow\n");
    }
    if usage.has_layout_direction || usage.has_transition_slide_h {
        out.push_str("import androidx.compose.ui.unit.LayoutDirection\n");
    }
    out.push_str("import androidx.compose.ui.unit.dp\n");
    if usage.has_basic_text || usage.has_text_field {
        out.push_str("import androidx.compose.ui.unit.sp\n");
    }
    if usage.has_dialog {
        out.push_str("import androidx.compose.ui.window.Dialog\n");
    }
    if usage.has_alert || usage.has_dialog {
        out.push_str("import androidx.compose.ui.window.DialogProperties\n");
    }
    if usage.has_z_index {
        out.push_str("import androidx.compose.ui.zIndex\n");
    }
    if usage.has_date_picker {
        out.push_str("import java.time.Instant\n");
        out.push_str("import java.time.LocalDate\n");
        out.push_str("import java.time.ZoneOffset\n");
    }
    if usage.has_async_disappear {
        out.push_str("import kotlinx.coroutines.MainScope\n");
    }
    if usage.has_async_action || usage.has_async_disappear {
        out.push_str("import kotlinx.coroutines.launch\n");
    }
}

pub(crate) fn lower_compose_hook_calls(
    hooks: &[ScreenHookDecl],
    ctx: &ScreenCtx<'_>,
) -> Result<Vec<KotlinStmt>, CompileError> {
    let mut out = Vec::with_capacity(hooks.len());
    for hook in hooks {
        let action_decl = ctx.actions.get(hook.action.as_str()).copied();
        let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, &hook.action);
        let mut call_args = Vec::with_capacity(hook.args.len());
        for (idx, arg) in hook.args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push((
                None,
                emit_expr_coerced(arg, &ctx.state_types, expected, &ctx.emit)?,
            ));
        }
        out.push(KotlinStmt::Expr(KotlinExpr::call(fn_name, call_args)));
    }
    Ok(out)
}

pub(crate) fn lower_compose_lifecycle_effects(
    screen: &Screen,
    use_app_store: bool,
    has_async_disappear: bool,
    ctx: &ScreenCtx<'_>,
) -> Result<Vec<ComposeBodyItem>, CompileError> {
    let key = if use_app_store {
        KotlinExpr::sym("isActive")
    } else {
        KotlinExpr::sym("Unit")
    };
    let mut items = Vec::new();
    if !screen.on_appear.is_empty() {
        let calls = lower_compose_hook_calls(&screen.on_appear, ctx)?;
        let body = if use_app_store {
            vec![ComposeBodyItem::stmt(KotlinStmt::IfElse {
                cond: KotlinExpr::sym("isActive"),
                then_body: calls,
                else_body: None,
                inline_single: false,
                brace_single: true,
            })]
        } else {
            calls.into_iter().map(ComposeBodyItem::stmt).collect()
        };
        items.push(ComposeBodyItem::Node(ComposeNode::Call {
            callee: "LaunchedEffect".to_string(),
            args: vec![(None, ComposeArgValue::Expr(key.clone()))],
            single_line: true,
            trailing_param: None,
            body: Some(body),
            deps: vec![],
        }));
    }
    if !screen.on_disappear.is_empty() {
        let calls = lower_compose_hook_calls(&screen.on_disappear, ctx)?;
        let inner_calls = if has_async_disappear {
            vec![KotlinStmt::LaunchBlock {
                scope: "MainScope()",
                body: calls,
                inline_single: false,
            }]
        } else {
            calls
        };
        let dispose_body = if use_app_store {
            vec![ComposeBodyItem::stmt(KotlinStmt::IfElse {
                cond: KotlinExpr::sym("isActive"),
                then_body: inner_calls,
                else_body: None,
                inline_single: false,
                brace_single: true,
            })]
        } else {
            inner_calls.into_iter().map(ComposeBodyItem::stmt).collect()
        };
        items.push(ComposeBodyItem::Node(ComposeNode::Call {
            callee: "DisposableEffect".to_string(),
            args: vec![(None, ComposeArgValue::Expr(key))],
            single_line: true,
            trailing_param: None,
            body: Some(vec![ComposeBodyItem::Node(ComposeNode::Call {
                callee: "onDispose".to_string(),
                args: vec![],
                single_line: true,
                trailing_param: None,
                body: Some(dispose_body),
                deps: vec![],
            })]),
            deps: vec![],
        }));
    }
    for (idx, hook) in screen.on_change.iter().enumerate() {
        let watch_code = emit_expr(&hook.watch, &ctx.state_types, None, &ctx.emit)?;
        let action_decl = ctx.actions.get(hook.action.as_str()).copied();
        let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, &hook.action);
        let mut call_args = Vec::with_capacity(hook.args.len());
        for (arg_idx, arg) in hook.args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(arg_idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push((
                None,
                emit_expr_coerced(arg, &ctx.state_types, expected, &ctx.emit)?,
            ));
        }
        let flag = format!("__refinelWatchInit{idx}");
        items.push(ComposeBodyItem::stmt(KotlinStmt::var_by(
            flag.clone(),
            KotlinExpr::TrailingLambdaCall {
                callee: Box::new(KotlinExpr::sym("remember")),
                args: vec![],
                params: None,
                body: vec![KotlinStmt::Expr(KotlinExpr::call(
                    "mutableStateOf",
                    vec![(None, KotlinExpr::LitBool(false))],
                ))],
                multiline: false,
            },
        )));
        items.push(ComposeBodyItem::Node(ComposeNode::Call {
            callee: "LaunchedEffect".to_string(),
            args: vec![(None, ComposeArgValue::Expr(watch_code))],
            single_line: true,
            trailing_param: None,
            body: Some(vec![ComposeBodyItem::stmt(KotlinStmt::IfElse {
                cond: KotlinExpr::sym(flag.clone()),
                then_body: vec![KotlinStmt::Expr(KotlinExpr::call(fn_name, call_args))],
                else_body: Some(vec![KotlinStmt::assign(
                    KotlinExpr::sym(flag),
                    KotlinExpr::LitBool(true),
                )]),
                inline_single: false,
                brace_single: true,
            })]),
            deps: vec![],
        }));
    }
    Ok(items)
}

pub(crate) fn build_compose_action_stmts_for_prop(
    ctx: &ScreenCtx<'_>,
    prop: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<KotlinStmt>, CompileError> {
    let emit_call = |p: &refinel_core::ast::PropEntry| -> Result<Vec<KotlinStmt>, CompileError> {
        let PropValue::ActionCall { name, args } = &p.value else {
            return Ok(vec![]);
        };
        let action_decl = ctx.actions.get(name.as_str()).copied();
        let is_async = action_decl.is_some_and(action_is_async);
        let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, name);
        let mut call_args = Vec::with_capacity(args.len());
        for (idx, arg) in args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push((None, emit_expr_coerced(arg, env, expected, &ctx.emit)?));
        }
        let call = KotlinExpr::call(fn_name, call_args);
        if is_async {
            Ok(vec![KotlinStmt::LaunchBlock {
                scope: "coroutineScope",
                body: vec![KotlinStmt::Expr(call)],
                inline_single: true,
            }])
        } else {
            Ok(vec![KotlinStmt::Expr(call)])
        }
    };
    let (base, states) = prop.raw_parts();
    let mut acc = match base {
        Some(p) => emit_call(p)?,
        None => vec![],
    };
    for st in states {
        if let Some(p) = st.prop(prop.name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), &ctx.emit)?;
            let override_stmts = emit_call(p)?;
            let else_body = if acc.is_empty() { None } else { Some(acc) };
            acc = vec![KotlinStmt::IfElse {
                cond,
                then_body: override_stmts,
                else_body,
                inline_single: true,
                brace_single: true,
            }];
        }
    }
    Ok(acc)
}

pub(crate) fn build_compose_action_stmts(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<KotlinStmt>, CompileError> {
    let sp = refinel_core::view_ir::StatefulProp::from_node(
        node,
        match prop_name {
            "on-tap" => "on-tap",
            "on-change" => "on-change",
            "on-submit" => "on-submit",
            "on-confirm" => "on-confirm",
            "on-dismiss" => "on-dismiss",
            "on-refresh" => "on-refresh",
            "on-long-press" => "on-long-press",
            "on-double-tap" => "on-double-tap",
            _ => return Ok(vec![]),
        },
    );
    build_compose_action_stmts_for_prop(ctx, &sp, env)
}

pub(crate) fn compose_ime_action(kw: Option<&str>) -> (&'static str, &'static str) {
    match kw {
        Some("default") => ("ImeAction.Default", "onDone"),
        Some("done") => ("ImeAction.Done", "onDone"),
        Some("go") => ("ImeAction.Go", "onGo"),
        Some("next") => ("ImeAction.Next", "onNext"),
        Some("search") => ("ImeAction.Search", "onSearch"),
        Some("send") => ("ImeAction.Send", "onSend"),
        _ => ("ImeAction.Done", "onDone"),
    }
}

pub(crate) fn build_compose_raw_action_call(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<(KotlinExpr, bool)>, CompileError> {
    let Some(prop) = node.prop(prop_name) else {
        return Ok(None);
    };
    let PropValue::ActionCall { name, args } = &prop.value else {
        return Ok(None);
    };
    let action_decl = ctx.actions.get(name.as_str()).copied();
    let is_async = action_decl.is_some_and(action_is_async);
    let fn_name = kotlin_action_call_target(ctx.app, ctx.emit.screen, name);
    let mut call_args = Vec::with_capacity(args.len());
    for (idx, arg) in args.iter().enumerate() {
        let expected = action_decl
            .and_then(|a| a.params.get(idx))
            .and_then(|p| p.ty.as_ref());
        call_args.push((None, emit_expr_coerced(arg, env, expected, &ctx.emit)?));
    }
    Ok(Some((KotlinExpr::call(fn_name, call_args), is_async)))
}

pub(crate) fn compose_keyboard_type(kw: Option<&str>) -> Option<&'static str> {
    match kw {
        Some("default") => Some("KeyboardType.Text"),
        Some("email") => Some("KeyboardType.Email"),
        Some("number") => Some("KeyboardType.Number"),
        Some("decimal") => Some("KeyboardType.Decimal"),
        Some("phone") => Some("KeyboardType.Phone"),
        Some("url") => Some("KeyboardType.Uri"),
        _ => None,
    }
}

pub(crate) fn lower_action_fn(
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<KotlinStmt, CompileError> {
    let is_async = action_is_async(action);
    let fn_name = kotlin_ident(&action.name);

    let shadow_len = ctx.shadow_len();
    let mut env = state_types.clone();
    let mut params = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = kotlin_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        params.push((p_ident, kotlin_type(&p_ty)));
        env.insert(param.name.as_str(), p_ty);
        ctx.push_shadow(&param.name);
    }

    let body = lower_stmt(&action.body, state_types, &env, ctx, &fn_name);
    ctx.pop_shadow_to(shadow_len);
    Ok(KotlinStmt::FunDecl {
        is_suspend: is_async,
        name: fn_name,
        params,
        ret_ty: None,
        body: body?,
    })
}

pub(crate) fn emit_action_fn(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    lower_action_fn(action, state_types, ctx)?.render(out, 1);
    Ok(())
}

pub(crate) fn lower_stmt(
    stmt: &Stmt,
    state_types: &HashMap<&str, ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
    action_fn_name: &str,
) -> Result<Vec<KotlinStmt>, CompileError> {
    match stmt {
        Stmt::Do { stmts, .. } => {
            let mut out = Vec::new();
            for s in stmts {
                out.extend(lower_stmt(s, state_types, env, ctx, action_fn_name)?);
            }
            Ok(out)
        }
        Stmt::Set { target, value, .. } => {
            let target_ident = kotlin_ident(target);
            let expected = state_types.get(target.as_str());
            let val_code = emit_expr_coerced(value, env, expected, ctx)?;
            Ok(vec![KotlinStmt::assign(
                KotlinExpr::sym(target_ident),
                val_code,
            )])
        }
        Stmt::Await { expr, .. } => Ok(vec![KotlinStmt::Expr(emit_expr(expr, env, None, ctx)?)]),
        Stmt::Animate { node_id, .. } => Ok(vec![compose_animation_trigger_tick_stmt(node_id)]),
        Stmt::Navigate { screen, args, .. } | Stmt::Replace { screen, args, .. } => {
            let method = if matches!(stmt, Stmt::Navigate { .. }) {
                "navigate"
            } else {
                "replace"
            };
            let target_screen = ctx
                .app
                .find_screen(screen)
                .ok_or_else(|| CompileError::Internal(format!("unknown screen '{screen}'")))?;
            let variant = route_variant_name(screen);
            let route_expr = if args.is_empty() {
                KotlinExpr::sym(format!("RefinelRoute.{variant}"))
            } else {
                let mut rendered_args = Vec::with_capacity(args.len());
                for (param, arg) in target_screen.params.iter().zip(args.iter()) {
                    let arg_code = emit_expr_coerced(arg, env, Some(&param.ty), ctx)?;
                    rendered_args.push((kotlin_ident(&param.name), arg_code));
                }
                KotlinExpr::RecordCall {
                    callee: format!("RefinelRoute.{variant}"),
                    fields: rendered_args,
                }
            };
            let receiver = if ctx.screen.is_some() {
                "__refinelStore"
            } else {
                "this"
            };
            Ok(vec![
                KotlinStmt::Expr(
                    KotlinExpr::sym(receiver).method(method, vec![(None, route_expr)]),
                ),
                KotlinStmt::ReturnDyn {
                    label: action_fn_name.to_string(),
                    value: None,
                },
            ])
        }
        Stmt::Back { .. } => {
            let receiver = if ctx.screen.is_some() {
                "__refinelStore"
            } else {
                "this"
            };
            Ok(vec![
                KotlinStmt::Expr(KotlinExpr::sym(receiver).method("back", vec![])),
                KotlinStmt::ReturnDyn {
                    label: action_fn_name.to_string(),
                    value: None,
                },
            ])
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
            let then_body = lower_stmt(then_branch, state_types, env, ctx, action_fn_name)?;
            let else_body = match else_branch {
                Some(eb) => Some(lower_stmt(eb, state_types, env, ctx, action_fn_name)?),
                None => None,
            };
            Ok(vec![KotlinStmt::IfElse {
                cond: cond_code,
                then_body,
                else_body,
                inline_single: false,
                brace_single: true,
            }])
        }
        Stmt::Let { bindings, body, .. } => {
            let shadow_len = ctx.shadow_len();
            let mut local_env = env.clone();
            let mut run_body = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_expr(&b.value, &local_env, b_ty.as_ref(), ctx)?;
                run_body.push(KotlinStmt::val(kotlin_ident(&b.name), b_code));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                ctx.push_shadow(&b.name);
            }
            let res = lower_stmt(body, state_types, &local_env, ctx, action_fn_name);
            ctx.pop_shadow_to(shadow_len);
            run_body.extend(res?);
            Ok(vec![KotlinStmt::RunBlock(run_body)])
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, scrut_ty.as_ref(), ctx)?;
            let mvar = ctx.next_match_var();
            let mut branches = Vec::with_capacity(arms.len());
            for arm in arms {
                let shadow_len = ctx.shadow_len();
                let mut arm_env = env.clone();
                let (cond_pat, binding_stmt, bound_name) = emit_kotlin_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mvar,
                    &mut arm_env,
                    ctx.app,
                );
                if let Some(bn) = bound_name {
                    ctx.push_shadow(bn);
                }
                let res = lower_stmt(&arm.body, state_types, &arm_env, ctx, action_fn_name);
                ctx.pop_shadow_to(shadow_len);
                let mut arm_body = Vec::new();
                if let Some(bind) = binding_stmt {
                    arm_body.push(bind);
                }
                arm_body.extend(res?);
                branches.push((cond_pat, arm_body));
            }
            Ok(vec![KotlinStmt::When {
                subject_var: Some(mvar),
                subject: Some(scrut_code),
                branches,
            }])
        }
        Stmt::Expr(expr) => Ok(vec![KotlinStmt::Expr(emit_expr(expr, env, None, ctx)?)]),
    }
}

pub(crate) fn emit_test_tag_expr(
    node_id: &str,
    key_suffix: Option<&[KotlinTemplatePart]>,
) -> KotlinExpr {
    match key_suffix {
        None => KotlinExpr::LitStr(node_id.to_string()),
        Some(suffix) => {
            let mut parts = Vec::with_capacity(1 + suffix.len());
            parts.push(KotlinTemplatePart::Lit(node_id.to_string()));
            parts.extend_from_slice(suffix);
            KotlinExpr::StrTemplate(parts)
        }
    }
}

pub(crate) fn lower_hoisted_alerts<'a>(
    ctx: &ScreenCtx<'a>,
    children: &'a [ViewNode],
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
) -> Result<Vec<ComposeNode>, CompileError> {
    let mut alerts = Vec::new();
    for child in children {
        if child.kind == ViewKind::Alert {
            let norm = refinel_core::view_ir::NormalizedNode::from_view_node(child, false);
            if let refinel_core::view_ir::ViewIrKind::Alert(air) = &norm.kind {
                alerts.push(
                    crate::components::overlays::AlertComponent::lower_hoisted_compose(
                        air, &norm, ctx, env, key_suffix,
                    )?,
                );
            }
        }
    }
    Ok(alerts)
}

pub(crate) fn lower_lazy_child<'a>(
    ctx: &ScreenCtx<'a>,
    child: &'a ViewNode,
    env: &HashMap<&'a str, ValueType>,
    key_suffix: Option<&[KotlinTemplatePart]>,
    child_scroll_v: bool,
    child_scroll_h: bool,
) -> Result<ComposeNode, CompileError> {
    match child.kind {
        ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog => Ok(ComposeNode::Empty),
        ViewKind::For => {
            ctx.emit.record_dep(ComposeDep::For);
            let for_loop = child.for_loop.as_ref().ok_or_else(|| {
                CompileError::Internal("for view node missing loop info".to_string())
            })?;
            let body = child.children.first().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;
            let for_id = child.id.as_deref().unwrap_or("");
            let items_ty = infer_expr_type(ctx.app, ctx.emit.screen, &for_loop.items, env, None);
            let elem_ty = match &items_ty {
                Some(ValueType::List(inner)) => (**inner).clone(),
                _ => {
                    return Err(CompileError::Internal(format!(
                        "for view node '{for_id}' items expression did not infer to a list type"
                    )));
                }
            };
            let items_code = emit_expr(&for_loop.items, env, items_ty.as_ref(), &ctx.emit)?;
            let item_ident = kotlin_ident(&for_loop.item_name);

            let shadow_len = ctx.emit.shadow_len();
            let mut loop_env = env.clone();
            loop_env.insert(for_loop.item_name.as_str(), elem_ty);
            ctx.emit.push_shadow(&for_loop.item_name);

            let res = if let Some(key_expr) = &for_loop.key {
                ctx.emit.record_dep(ComposeDep::LazyItems);
                let key_var = ctx.emit.next_for_key_var();
                let key_code = emit_expr(key_expr, &loop_env, None, &ctx.emit)?;
                let mut next_suffix = key_suffix.map(|s| s.to_vec()).unwrap_or_default();
                next_suffix.push(KotlinTemplatePart::Lit("#".to_string()));
                next_suffix.push(KotlinTemplatePart::Expr(KotlinExpr::sym(key_var.clone())));
                let body_node = lower_view_node(
                    ctx,
                    body,
                    &loop_env,
                    Some(&next_suffix),
                    false,
                    None,
                    child_scroll_v,
                    child_scroll_h,
                )?;
                Ok(ComposeNode::Call {
                    callee: "items".to_string(),
                    args: vec![
                        (Some("items"), ComposeArgValue::Expr(items_code)),
                        (
                            Some("key"),
                            ComposeArgValue::Lambda(ComposeLambda::inline_with_params(
                                item_ident.clone(),
                                vec![KotlinStmt::Expr(KotlinExpr::StrTemplate(vec![
                                    KotlinTemplatePart::Lit(format!("f:{for_id}:")),
                                    KotlinTemplatePart::Expr(key_code.clone()),
                                ]))],
                            )),
                        ),
                    ],
                    single_line: false,
                    trailing_param: Some(item_ident),
                    body: Some(vec![
                        ComposeBodyItem::stmt(KotlinStmt::val(key_var, key_code)),
                        ComposeBodyItem::Node(body_node),
                    ]),
                    deps: vec![ComposeDep::LazyItems],
                })
            } else {
                ctx.emit.record_dep(ComposeDep::LazyItemsIndexed);
                let mut next_suffix = key_suffix.map(|s| s.to_vec()).unwrap_or_default();
                next_suffix.push(KotlinTemplatePart::Lit("#".to_string()));
                next_suffix.push(KotlinTemplatePart::Expr(KotlinExpr::sym("__idx")));
                let body_node = lower_view_node(
                    ctx,
                    body,
                    &loop_env,
                    Some(&next_suffix),
                    false,
                    None,
                    child_scroll_v,
                    child_scroll_h,
                )?;
                Ok(ComposeNode::Call {
                    callee: "itemsIndexed".to_string(),
                    args: vec![
                        (Some("items"), ComposeArgValue::Expr(items_code)),
                        (
                            Some("key"),
                            ComposeArgValue::Lambda(ComposeLambda::inline_with_params(
                                "__idx, _",
                                vec![KotlinStmt::Expr(KotlinExpr::StrTemplate(vec![
                                    KotlinTemplatePart::Lit(format!("f:{for_id}:")),
                                    KotlinTemplatePart::Var("__idx"),
                                ]))],
                            )),
                        ),
                    ],
                    single_line: false,
                    trailing_param: Some(format!("__idx, {item_ident}")),
                    body: Some(vec![ComposeBodyItem::Node(body_node)]),
                    deps: vec![ComposeDep::LazyItemsIndexed],
                })
            };
            ctx.emit.pop_shadow_to(shadow_len);
            res
        }
        ViewKind::If => {
            ctx.emit.record_dep(ComposeDep::If);
            let cond = child.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), &ctx.emit)?;
            let then_node = lower_lazy_child(
                ctx,
                &child.children[0],
                env,
                key_suffix,
                child_scroll_v,
                child_scroll_h,
            )?;
            let else_body = if let Some(else_node) = child.children.get(1) {
                Some(vec![ComposeBodyItem::Node(lower_lazy_child(
                    ctx,
                    else_node,
                    env,
                    key_suffix,
                    child_scroll_v,
                    child_scroll_h,
                )?)])
            } else {
                None
            };
            Ok(ComposeNode::IfElse {
                cond: cond_code,
                then_body: vec![ComposeBodyItem::Node(then_node)],
                else_body,
                deps: vec![ComposeDep::If],
            })
        }
        _ => {
            let static_id = child.id.as_deref().unwrap_or("");
            if let Some(vis_prop) = child.prop("visible") {
                match &vis_prop.value {
                    PropValue::Literal(LiteralValue::Bool(false)) => return Ok(ComposeNode::Empty),
                    PropValue::Expr { expr, .. } => {
                        let cond_code = emit_expr(expr, env, Some(&ValueType::Bool), &ctx.emit)?;
                        let inner = lower_view_node_inner(
                            ctx,
                            child,
                            env,
                            key_suffix,
                            false,
                            None,
                            child_scroll_v,
                            child_scroll_h,
                        )?;
                        let item_node = ComposeNode::Call {
                            callee: "item".to_string(),
                            args: vec![(
                                Some("key"),
                                ComposeArgValue::Expr(KotlinExpr::LitStr(format!("s:{static_id}"))),
                            )],
                            single_line: true,
                            trailing_param: None,
                            body: Some(vec![ComposeBodyItem::Node(inner)]),
                            deps: Vec::new(),
                        };
                        return Ok(ComposeNode::IfElse {
                            cond: cond_code,
                            then_body: vec![ComposeBodyItem::Node(item_node)],
                            else_body: None,
                            deps: Vec::new(),
                        });
                    }
                    _ => {}
                }
            }
            let inner = lower_view_node_inner(
                ctx,
                child,
                env,
                key_suffix,
                false,
                None,
                child_scroll_v,
                child_scroll_h,
            )?;
            Ok(ComposeNode::Call {
                callee: "item".to_string(),
                args: vec![(
                    Some("key"),
                    ComposeArgValue::Expr(KotlinExpr::LitStr(format!("s:{static_id}"))),
                )],
                single_line: true,
                trailing_param: None,
                body: Some(vec![ComposeBodyItem::Node(inner)]),
                deps: Vec::new(),
            })
        }
    }
}

pub(crate) fn wrap_pull_refresh_box(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    outer_modifier: ComposeModChain,
    body: ComposeNode,
) -> Result<ComposeNode, CompileError> {
    let ref_var = format!("__refinelRefreshing_{}", ctx.emit.next_local_id());
    let (raw_call, is_async) = build_compose_raw_action_call(ctx, node, "on-refresh", env)?
        .ok_or_else(|| CompileError::Internal("on-refresh must be an action call".to_string()))?;
    let try_reset = KotlinStmt::TryFinally {
        try_body: vec![KotlinStmt::Expr(raw_call)],
        finally_body: vec![KotlinStmt::assign(
            KotlinExpr::sym(ref_var.clone()),
            KotlinExpr::LitBool(false),
        )],
    };
    let refresh_action = if is_async {
        KotlinStmt::LaunchBlock {
            scope: "coroutineScope",
            body: vec![try_reset],
            inline_single: false,
        }
    } else {
        try_reset
    };
    let on_refresh_lambda = ComposeLambda {
        params: None,
        body: vec![ComposeBodyItem::stmt(KotlinStmt::IfElse {
            cond: KotlinExpr::unary("!", KotlinExpr::sym(ref_var.clone())),
            then_body: vec![
                KotlinStmt::assign(KotlinExpr::sym(ref_var.clone()), KotlinExpr::LitBool(true)),
                refresh_action,
            ],
            else_body: None,
            inline_single: false,
            brace_single: true,
        })],
        multiline: true,
    };
    let ptr_node = ComposeNode::call_multi(
        "PullToRefreshBox",
        vec![
            (
                Some("isRefreshing"),
                ComposeArgValue::Expr(KotlinExpr::sym(ref_var.clone())),
            ),
            (
                Some("onRefresh"),
                ComposeArgValue::Lambda(on_refresh_lambda),
            ),
            (Some("modifier"), ComposeArgValue::Mod(outer_modifier)),
        ],
        Some(vec![ComposeBodyItem::Node(body)]),
        vec![ComposeDep::PullRefresh],
    );
    Ok(ComposeNode::Seq {
        items: vec![
            ComposeBodyItem::stmt(KotlinStmt::var_by(
                ref_var,
                KotlinExpr::TrailingLambdaCall {
                    callee: Box::new(KotlinExpr::sym("remember")),
                    args: vec![],
                    params: None,
                    body: vec![KotlinStmt::Expr(KotlinExpr::call(
                        "mutableStateOf",
                        vec![(None, KotlinExpr::LitBool(false))],
                    ))],
                    multiline: false,
                },
            )),
            ComposeBodyItem::Node(ptr_node),
        ],
        deps: vec![ComposeDep::PullRefresh],
    })
}

pub(crate) fn wrap_pull_refresh_box_for_prop(
    ctx: &ScreenCtx<'_>,
    on_refresh: &refinel_core::view_ir::StatefulProp<'_>,
    env: &HashMap<&str, ValueType>,
    outer_modifier: ComposeModChain,
    body: ComposeNode,
) -> Result<ComposeNode, CompileError> {
    let ref_var = format!("__refinelRefreshing_{}", ctx.emit.next_local_id());
    let refresh_stmts = build_compose_action_stmts_for_prop(ctx, on_refresh, env)?;
    let has_launch = refresh_stmts
        .iter()
        .any(|s| matches!(s, KotlinStmt::LaunchBlock { .. }));
    let unwrapped_stmts: Vec<KotlinStmt> = refresh_stmts
        .into_iter()
        .flat_map(|s| match s {
            KotlinStmt::LaunchBlock { body, .. } => body,
            other => vec![other],
        })
        .collect();
    let try_reset = KotlinStmt::TryFinally {
        try_body: unwrapped_stmts,
        finally_body: vec![KotlinStmt::assign(
            KotlinExpr::sym(ref_var.clone()),
            KotlinExpr::LitBool(false),
        )],
    };
    let refresh_action = if has_launch {
        KotlinStmt::LaunchBlock {
            scope: "coroutineScope",
            body: vec![try_reset],
            inline_single: false,
        }
    } else {
        try_reset
    };
    let on_refresh_lambda = ComposeLambda {
        params: None,
        body: vec![ComposeBodyItem::stmt(KotlinStmt::IfElse {
            cond: KotlinExpr::unary("!", KotlinExpr::sym(ref_var.clone())),
            then_body: vec![
                KotlinStmt::assign(KotlinExpr::sym(ref_var.clone()), KotlinExpr::LitBool(true)),
                refresh_action,
            ],
            else_body: None,
            inline_single: false,
            brace_single: true,
        })],
        multiline: true,
    };
    let ptr_node = ComposeNode::call_multi(
        "PullToRefreshBox",
        vec![
            (
                Some("isRefreshing"),
                ComposeArgValue::Expr(KotlinExpr::sym(ref_var.clone())),
            ),
            (
                Some("onRefresh"),
                ComposeArgValue::Lambda(on_refresh_lambda),
            ),
            (Some("modifier"), ComposeArgValue::Mod(outer_modifier)),
        ],
        Some(vec![ComposeBodyItem::Node(body)]),
        vec![ComposeDep::PullRefresh],
    );
    Ok(ComposeNode::Seq {
        items: vec![
            ComposeBodyItem::stmt(KotlinStmt::var_by(
                ref_var,
                KotlinExpr::TrailingLambdaCall {
                    callee: Box::new(KotlinExpr::sym("remember")),
                    args: vec![],
                    params: None,
                    body: vec![KotlinStmt::Expr(KotlinExpr::call(
                        "mutableStateOf",
                        vec![(None, KotlinExpr::LitBool(false))],
                    ))],
                    multiline: false,
                },
            )),
            ComposeBodyItem::Node(ptr_node),
        ],
        deps: vec![ComposeDep::PullRefresh],
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_pull_refresh_modifiers(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &KotlinExpr,
    node_id: &str,
    parent_stack: Option<ViewKind>,
    skip_scroll: bool,
) -> Result<(ComposeModChain, ComposeModChain), CompileError> {
    let mut outer = ComposeModChain::new();
    if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env, parent_stack)? {
        outer.push(w);
    }
    append_compose_margin(&mut outer, &ctx.emit, node, env)?;
    append_size_modifiers(&mut outer, &ctx.emit, node, env, is_root, parent_stack)?;
    append_z_index_modifier(&mut outer, &ctx.emit, node, env)?;

    let mut inner = ComposeModChain::new();
    let has_bounded_h = is_root
        || node.prop("height").is_some()
        || (matches!(parent_stack, Some(ViewKind::VStack)) && node.prop("flex").is_some());
    let has_bounded_w = node.prop("width").is_some()
        || node.kind == ViewKind::Grid
        || (matches!(parent_stack, Some(ViewKind::HStack)) && node.prop("flex").is_some());
    if has_bounded_h {
        inner.push_expr_call("fillMaxSize", vec![]);
    } else if has_bounded_w {
        inner.push_expr_call("fillMaxWidth", vec![]);
    }
    append_offset_modifier(&mut inner, &ctx.emit, node, env)?;
    append_shadow_modifier(&mut inner, &ctx.emit, node, env)?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, KotlinExpr::DpInt(0))?;
    append_clip_modifier(&mut inner, &ctx.emit, node, env, &shape_expr, false)?;
    append_background_modifiers(&mut inner, &ctx.emit, node, env)?;
    append_border_modifier(&mut inner, &ctx.emit, node, env, &shape_expr)?;
    append_compose_gesture_modifier(&mut inner, ctx, node, env, node_id)?;
    if !skip_scroll {
        match ScrollAxis::from_node(node) {
            ScrollAxis::Vertical => {
                inner.push_expr_call(
                    "verticalScroll",
                    vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                );
                inner.push_dep(ComposeDep::VScroll);
            }
            ScrollAxis::Horizontal => {
                inner.push_expr_call(
                    "horizontalScroll",
                    vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                );
                inner.push_dep(ComposeDep::HScroll);
            }
            ScrollAxis::Both => {
                inner.push_expr_call(
                    "verticalScroll",
                    vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                );
                inner.push_expr_call(
                    "horizontalScroll",
                    vec![(None, KotlinExpr::call("rememberScrollState", vec![]))],
                );
                inner.push_dep(ComposeDep::VScroll);
                inner.push_dep(ComposeDep::HScroll);
            }
            ScrollAxis::None => {}
        }
    }
    append_ignores_safe_area_modifier(&mut inner, &ctx.emit, node, env, is_root)?;
    append_compose_padding(&mut inner, &ctx.emit, node, env, Some(KotlinExpr::DpInt(0)))?;
    append_visual_effects_modifiers(&mut inner, &ctx.emit, node, env)?;
    append_interaction_track_modifiers(&mut inner, &ctx.emit, node, test_tag);
    if let Some(anim) = compose_animation_modifier_stateful(node, &ctx.emit, env)? {
        inner.push(anim);
    }
    append_a11y_modifiers(&mut inner, &ctx.emit, node, env)?;
    inner.push_expr_call("testTag", vec![(None, test_tag.clone())]);
    Ok((outer, inner))
}
