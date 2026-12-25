use refinel_core::ast::{
    ActionDecl, App, Expr, Screen, ScreenChangeHookDecl, ScreenHookDecl, Stmt, ValueType, ViewKind,
    ViewNode,
};
use refinel_core::{
    CompileError, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR, infer_expr_type,
    screen_actions_or_ticks_use_viewport, screen_uses_viewport, stmt_contains_async_capability,
    stmt_uses_viewport, topo_sort_deriveds,
};
use std::collections::HashMap;
use std::fmt::Write as _;

use super::ast::{SwiftBodyItem, SwiftExpr, SwiftMod, SwiftStmt, SwiftView};
use super::expr::*;
use super::modifiers::*;
use super::pipeline::lower_view_node;
use super::runtime_files::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlexAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct InheritedTypography<'a> {
    pub(crate) font: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) weight: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) size: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) color: Option<refinel_core::view_ir::StatefulProp<'a>>,
    pub(crate) text_transform: Option<refinel_core::view_ir::StatefulProp<'a>>,
}

#[derive(Clone, Copy)]
pub(crate) struct EmitCtx<'a> {
    pub(crate) app: &'a App,
    pub(crate) screen: Option<&'a Screen>,
    pub(crate) auto_await: bool,
    pub(crate) shared_store_prefix: Option<&'static str>,
    pub(crate) current_view_id_expr: Option<&'a SwiftExpr>,
    pub(crate) loop_entries: &'a [String],
    pub(crate) ancestor_scroll_v: bool,
    pub(crate) ancestor_scroll_h: bool,
    pub(crate) parent_flex_axis: Option<FlexAxis>,
    pub(crate) in_pure_fn: bool,
    pub(crate) local_names: &'a [&'a str],
    pub(crate) inherited_typography: Option<InheritedTypography<'a>>,
}

pub(crate) fn collect_screen_overlays<'a>(
    node: &'a ViewNode,
    sheets: &mut Vec<&'a ViewNode>,
    dialogs: &mut Vec<&'a ViewNode>,
) {
    match node.kind {
        ViewKind::Sheet => {
            sheets.push(node);
            return;
        }
        ViewKind::Dialog => {
            dialogs.push(node);
            return;
        }
        _ => {}
    }
    for child in &node.children {
        collect_screen_overlays(child, sheets, dialogs);
    }
}

pub(crate) fn emit_screen_file(
    app: &App,
    screen: &Screen,
    view_name: &str,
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
    let mut actions_map: HashMap<&str, &ActionDecl> =
        app.actions.iter().map(|a| (a.name.as_str(), a)).collect();
    for a in &screen.actions {
        actions_map.insert(a.name.as_str(), a);
    }
    let pure_ctx = EmitCtx {
        app,
        screen: Some(screen),
        auto_await: false,
        shared_store_prefix: None,
        current_view_id_expr: None,
        loop_entries: &[],
        ancestor_scroll_v: false,
        ancestor_scroll_h: false,
        parent_flex_axis: None,
        in_pure_fn: false,
        local_names: &[],
        inherited_typography: None,
    };

    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    let _ = writeln!(out, "public struct {view_name}: View {{");
    let uses_animation_triggers = screen.actions.iter().any(|a| a.body.contains_animate())
        || refinel_core::view_has_animation_trigger(&screen.view);
    let uses_viewport = screen_uses_viewport(screen);
    let actions_use_viewport = screen_actions_or_ticks_use_viewport(screen);
    let interaction_targets = refinel_core::collect_view_interaction_targets(&screen.view);
    let has_lifecycle_hooks = screen_has_lifecycle_hooks(screen);

    if use_app_store {
        out.push_str("    @ObservedObject private var refinelStore: RefinelAppStore\n");
        if has_lifecycle_hooks {
            out.push_str("    private let isActive: Bool\n");
        }
    }

    for param in &screen.params {
        let ident = swift_ident(&param.name);
        let ty = swift_type(&param.ty);
        let _ = writeln!(out, "    private let {ident}: {ty}");
    }

    if use_app_store {
        for st in &screen.states {
            let ident = swift_ident(&st.name);
            let ty = swift_type(&st.ty);
            let _ = writeln!(out, "    @State private var {ident}: {ty}");
        }
    } else {
        for st in &screen.states {
            let ident = swift_ident(&st.name);
            let ty = swift_type(&st.ty);
            let init_code =
                emit_expr_coerced(&st.init, &HashMap::new(), Some(&st.ty), &pure_ctx)?.render();
            let _ = writeln!(out, "    @State private var {ident}: {ty} = {init_code}");
        }
    }

    if uses_animation_triggers {
        out.push_str("    @State private var __refinelMotionReplay: [String: Int] = [:]\n");
    }
    if actions_use_viewport {
        out.push_str("    @State private var refinelViewportWidthState: Double = 1280\n");
        out.push_str("    @State private var refinelViewportHeightState: Double = 800\n");
    }
    if !interaction_targets.hovered.is_empty() {
        out.push_str("    @State private var __refinelHovered: Set<String> = []\n");
    }
    if !interaction_targets.pressed.is_empty() {
        out.push_str("    @State private var __refinelPressed: Set<String> = []\n");
    }
    if !interaction_targets.focused.is_empty() {
        out.push_str("    @FocusState private var __refinelFocused: String?\n");
    }

    if use_app_store && !app.states.is_empty() {
        let mut wrote_header = false;
        for st in &app.states {
            if screen.states.iter().any(|s| s.name == st.name)
                || screen.derived.iter().any(|d| d.name == st.name)
                || screen.params.iter().any(|p| p.name == st.name)
            {
                continue;
            }
            if !wrote_header {
                out.push('\n');
                wrote_header = true;
            }
            let ident = swift_ident(&st.name);
            let ty = swift_type(&st.ty);
            let _ = writeln!(out, "    private var {ident}: {ty} {{");
            let _ = writeln!(out, "        get {{ refinelStore.{ident} }}");
            let _ = writeln!(
                out,
                "        nonmutating set {{ refinelStore.{ident} = newValue }}"
            );
            out.push_str("    }\n");
        }
    }

    if !screen.derived.is_empty() {
        let order = topo_sort_deriveds(&screen.derived).map_err(|cycle| {
            CompileError::Internal(format!(
                "cyclic screen derived state: {}",
                cycle.join(" -> ")
            ))
        })?;
        for idx in order {
            let d = &screen.derived[idx];
            let ident = swift_ident(&d.name);
            let ty = swift_type(&d.ty);
            let expr_code =
                emit_expr_coerced(&d.expr, &state_types, Some(&d.ty), &pure_ctx)?.render();
            out.push('\n');
            let _ = writeln!(out, "    private var {ident}: {ty} {{");
            let _ = writeln!(out, "        {expr_code}");
            out.push_str("    }\n");
        }
    }

    if use_app_store
        || !screen.states.is_empty()
        || !screen.derived.is_empty()
        || uses_animation_triggers
        || !interaction_targets.is_empty()
    {
        out.push('\n');
    }

    if use_app_store {
        let mut init_params = vec!["store: RefinelAppStore".to_string()];
        for param in &screen.params {
            init_params.push(format!(
                "{}: {}",
                swift_ident(&param.name),
                swift_type(&param.ty)
            ));
        }
        if has_lifecycle_hooks {
            init_params.push("isActive: Bool = true".to_string());
        }
        let _ = writeln!(out, "    public init({}) {{", init_params.join(", "));
        out.push_str("        self._refinelStore = ObservedObject(wrappedValue: store)\n");
        if has_lifecycle_hooks {
            out.push_str("        self.isActive = isActive\n");
        }
        for param in &screen.params {
            let ident = swift_ident(&param.name);
            let _ = writeln!(out, "        self.{ident} = {ident}");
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
        let init_ctx = EmitCtx {
            app,
            screen: Some(screen),
            auto_await: false,
            shared_store_prefix: Some("store."),
            current_view_id_expr: None,
            loop_entries: &[],
            ancestor_scroll_v: false,
            ancestor_scroll_h: false,
            parent_flex_axis: None,
            in_pure_fn: false,
            local_names: &[],
            inherited_typography: None,
        };
        for st in &screen.states {
            let ident = swift_ident(&st.name);
            let init_code =
                emit_expr_coerced(&st.init, &init_env, Some(&st.ty), &init_ctx)?.render();
            let _ = writeln!(
                out,
                "        self._{ident} = State(initialValue: {init_code})"
            );
        }
        out.push_str("    }\n\n");
    } else {
        out.push_str("    public init() {}\n\n");
    }

    let mut hoisted_sheets = Vec::new();
    let mut hoisted_dialogs = Vec::new();
    collect_screen_overlays(&screen.view, &mut hoisted_sheets, &mut hoisted_dialogs);

    out.push_str("    public var body: some View {\n");
    let mut loop_counter = 0usize;
    let has_change_hooks = !screen.on_change.is_empty();
    let has_overlays = !hoisted_sheets.is_empty() || !hoisted_dialogs.is_empty();
    let mut root_view = lower_view_node(
        &pure_ctx,
        &screen.view,
        &state_types,
        &actions_map,
        true,
        &mut loop_counter,
        &[],
    )?;

    let mut outer_mods = Vec::new();
    if has_lifecycle_hooks {
        outer_mods.extend(build_swift_lifecycle_modifiers(
            screen,
            use_app_store,
            &actions_map,
            &state_types,
            &pure_ctx,
        )?);
    }
    if has_change_hooks {
        outer_mods.extend(build_swift_change_modifiers(
            &screen.on_change,
            &actions_map,
            &state_types,
            &pure_ctx,
        )?);
    }
    if let Some(safe_mod) = build_ignores_safe_area_modifier(&pure_ctx, &screen.view, &state_types)?
    {
        outer_mods.push(safe_mod);
    }

    let body_view = if uses_viewport {
        let mut inner_mods = Vec::new();
        if actions_use_viewport {
            inner_mods.push(SwiftMod::closure(
                "onAppear",
                vec![],
                None,
                vec![
                    SwiftBodyItem::stmt(SwiftStmt::Assign {
                        target: SwiftExpr::sym("refinelViewportWidthState"),
                        op: "=",
                        value: SwiftExpr::call(
                            "Double",
                            vec![(None, SwiftExpr::sym("refinelViewportProxy.size.width"))],
                        ),
                    }),
                    SwiftBodyItem::stmt(SwiftStmt::Assign {
                        target: SwiftExpr::sym("refinelViewportHeightState"),
                        op: "=",
                        value: SwiftExpr::call(
                            "Double",
                            vec![(None, SwiftExpr::sym("refinelViewportProxy.size.height"))],
                        ),
                    }),
                ],
            ));
            inner_mods.push(SwiftMod::closure(
                "onChange",
                vec![(Some("of"), SwiftExpr::sym("refinelViewportProxy.size"))],
                Some("_, newSize".to_string()),
                vec![
                    SwiftBodyItem::stmt(SwiftStmt::Assign {
                        target: SwiftExpr::sym("refinelViewportWidthState"),
                        op: "=",
                        value: SwiftExpr::call(
                            "Double",
                            vec![(None, SwiftExpr::sym("newSize.width"))],
                        ),
                    }),
                    SwiftBodyItem::stmt(SwiftStmt::Assign {
                        target: SwiftExpr::sym("refinelViewportHeightState"),
                        op: "=",
                        value: SwiftExpr::call(
                            "Double",
                            vec![(None, SwiftExpr::sym("newSize.height"))],
                        ),
                    }),
                ],
            ));
        }
        let dialog_norms: Vec<refinel_core::view_ir::NormalizedNode<'_>> = hoisted_dialogs
            .iter()
            .map(|d| refinel_core::view_ir::NormalizedNode::from_view_node(d, false))
            .collect();
        let dialog_pairs: Vec<(
            &refinel_core::view_ir::DialogIr<'_>,
            &refinel_core::view_ir::NormalizedNode<'_>,
        )> = dialog_norms
            .iter()
            .filter_map(|dn| match &dn.kind {
                refinel_core::view_ir::ViewIrKind::Dialog(dir) => Some((dir, dn)),
                _ => None,
            })
            .collect();
        let no_dialog_open_guard =
            swift_no_overlay_open_guard(&pure_ctx, &hoisted_dialogs, "dialog")?;
        for sheet_node in &hoisted_sheets {
            let sheet_norm =
                refinel_core::view_ir::NormalizedNode::from_view_node(sheet_node, false);
            if let refinel_core::view_ir::ViewIrKind::Sheet(sir) = &sheet_norm.kind {
                inner_mods.push(
                    crate::components::overlays::SheetComponent::lower_swift_modifier(
                        sir,
                        &sheet_norm,
                        &dialog_pairs,
                        no_dialog_open_guard.as_ref(),
                        &pure_ctx,
                        &state_types,
                        &actions_map,
                        &mut loop_counter,
                    )?,
                );
            }
        }
        if !dialog_pairs.is_empty() {
            let root_guard = swift_no_sheet_open_guard(&pure_ctx, &hoisted_sheets)?;
            inner_mods.push(
                crate::components::overlays::DialogComponent::lower_swift_overlay(
                    &pure_ctx,
                    &dialog_pairs,
                    root_guard.as_ref(),
                    &state_types,
                    &actions_map,
                    &mut loop_counter,
                )?,
            );
        }
        root_view = root_view.with_modifiers(inner_mods);
        SwiftView::Block {
            callee: "GeometryReader".to_string(),
            args: vec![],
            force_parens: false,
            param: Some("refinelViewportProxy".to_string()),
            body: vec![
                SwiftBodyItem::stmt(SwiftStmt::Let {
                    name: "refinelViewportWidth".to_string(),
                    ty: None,
                    value: SwiftExpr::call(
                        "Double",
                        vec![(None, SwiftExpr::sym("refinelViewportProxy.size.width"))],
                    ),
                }),
                SwiftBodyItem::stmt(SwiftStmt::Let {
                    name: "refinelViewportHeight".to_string(),
                    ty: None,
                    value: SwiftExpr::call(
                        "Double",
                        vec![(None, SwiftExpr::sym("refinelViewportProxy.size.height"))],
                    ),
                }),
                SwiftBodyItem::stmt(SwiftStmt::Let {
                    name: "_".to_string(),
                    ty: None,
                    value: SwiftExpr::TupleLit(vec![
                        SwiftExpr::sym("refinelViewportWidth"),
                        SwiftExpr::sym("refinelViewportHeight"),
                    ]),
                }),
                SwiftBodyItem::View(root_view),
            ],
            trailing: vec![],
            modifiers: outer_mods,
            hang_modifiers: false,
        }
    } else {
        let mut overlay_mods = Vec::new();
        let dialog_norms: Vec<refinel_core::view_ir::NormalizedNode<'_>> = hoisted_dialogs
            .iter()
            .map(|d| refinel_core::view_ir::NormalizedNode::from_view_node(d, false))
            .collect();
        let dialog_pairs: Vec<(
            &refinel_core::view_ir::DialogIr<'_>,
            &refinel_core::view_ir::NormalizedNode<'_>,
        )> = dialog_norms
            .iter()
            .filter_map(|dn| match &dn.kind {
                refinel_core::view_ir::ViewIrKind::Dialog(dir) => Some((dir, dn)),
                _ => None,
            })
            .collect();
        let no_dialog_open_guard =
            swift_no_overlay_open_guard(&pure_ctx, &hoisted_dialogs, "dialog")?;
        for sheet_node in &hoisted_sheets {
            let sheet_norm =
                refinel_core::view_ir::NormalizedNode::from_view_node(sheet_node, false);
            if let refinel_core::view_ir::ViewIrKind::Sheet(sir) = &sheet_norm.kind {
                overlay_mods.push(
                    crate::components::overlays::SheetComponent::lower_swift_modifier(
                        sir,
                        &sheet_norm,
                        &dialog_pairs,
                        no_dialog_open_guard.as_ref(),
                        &pure_ctx,
                        &state_types,
                        &actions_map,
                        &mut loop_counter,
                    )?,
                );
            }
        }
        if !dialog_pairs.is_empty() {
            let root_guard = swift_no_sheet_open_guard(&pure_ctx, &hoisted_sheets)?;
            overlay_mods.push(
                crate::components::overlays::DialogComponent::lower_swift_overlay(
                    &pure_ctx,
                    &dialog_pairs,
                    root_guard.as_ref(),
                    &state_types,
                    &actions_map,
                    &mut loop_counter,
                )?,
            );
        }
        let needs_group = (has_lifecycle_hooks || has_change_hooks || has_overlays)
            && matches!(screen.view.kind, ViewKind::If | ViewKind::For);
        let mut all_mods = outer_mods;
        all_mods.extend(overlay_mods);
        if needs_group {
            SwiftView::block("Group", vec![SwiftBodyItem::View(root_view)]).with_modifiers(all_mods)
        } else {
            root_view.with_modifiers(all_mods)
        }
    };
    body_view.render(&mut out, 2);
    out.push_str("    }\n");

    let pure_fn_ctx = EmitCtx {
        in_pure_fn: true,
        ..pure_ctx
    };
    for f in &screen.functions {
        out.push('\n');
        emit_pure_fn(&mut out, f, &pure_fn_ctx, "private static ", 1)?;
    }

    let action_ctx = EmitCtx {
        app,
        screen: Some(screen),
        auto_await: true,
        shared_store_prefix: None,
        current_view_id_expr: None,
        loop_entries: &[],
        ancestor_scroll_v: false,
        ancestor_scroll_h: false,
        parent_flex_axis: None,
        in_pure_fn: false,
        local_names: &[],
        inherited_typography: None,
    };
    for action in &screen.actions {
        out.push('\n');
        emit_action_method(&mut out, action, &state_types, &action_ctx)?;
    }

    out.push_str("}\n");
    Ok(out)
}

pub(crate) fn build_swift_hook_calls(
    hooks: &[ScreenHookDecl],
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<Vec<SwiftStmt>, CompileError> {
    let mut calls: Vec<(SwiftExpr, bool)> = Vec::with_capacity(hooks.len());
    let mut any_async = false;
    for hook in hooks {
        let action_decl = actions.get(hook.action.as_str()).copied();
        let is_async =
            action_decl.is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
        any_async |= is_async;
        let method = swift_action_call_target(ctx.app, ctx.screen, &hook.action);
        let mut call_args = Vec::with_capacity(hook.args.len());
        for (idx, arg) in hook.args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push((None, emit_expr_coerced(arg, env, expected, ctx)?));
        }
        calls.push((SwiftExpr::call(method, call_args), is_async));
    }
    if any_async {
        let body = calls
            .into_iter()
            .map(|(call, is_async)| SwiftStmt::Expr(if is_async { call.awaited() } else { call }))
            .collect();
        Ok(vec![SwiftStmt::TaskBlock {
            qualified: swift_shadows_concurrency_task(ctx.app),
            body,
        }])
    } else {
        Ok(calls
            .into_iter()
            .map(|(call, _)| SwiftStmt::Expr(call))
            .collect())
    }
}

pub(crate) fn build_swift_lifecycle_modifiers(
    screen: &Screen,
    use_app_store: bool,
    actions: &HashMap<&str, &ActionDecl>,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let has_appear = !screen.on_appear.is_empty();
    let has_disappear = !screen.on_disappear.is_empty();
    let mut mods = Vec::new();
    if !use_app_store {
        if has_appear {
            let body = build_swift_hook_calls(&screen.on_appear, actions, state_types, ctx)?
                .into_iter()
                .map(SwiftBodyItem::stmt)
                .collect();
            mods.push(SwiftMod::closure("onAppear", vec![], None, body));
        }
        if has_disappear {
            let body = build_swift_hook_calls(&screen.on_disappear, actions, state_types, ctx)?
                .into_iter()
                .map(SwiftBodyItem::stmt)
                .collect();
            mods.push(SwiftMod::closure("onDisappear", vec![], None, body));
        }
        return Ok(mods);
    }

    if has_appear {
        let calls = build_swift_hook_calls(&screen.on_appear, actions, state_types, ctx)?;
        mods.push(SwiftMod::closure(
            "onAppear",
            vec![],
            None,
            vec![SwiftBodyItem::stmt(SwiftStmt::IfElse {
                cond: SwiftExpr::sym("isActive"),
                then_body: calls,
                else_body: None,
                inline_single: false,
            })],
        ));
    }
    let active_stmt = if has_appear && has_disappear {
        let appear_calls = build_swift_hook_calls(&screen.on_appear, actions, state_types, ctx)?;
        let disappear_calls =
            build_swift_hook_calls(&screen.on_disappear, actions, state_types, ctx)?;
        SwiftStmt::IfElse {
            cond: SwiftExpr::sym("active"),
            then_body: appear_calls,
            else_body: Some(disappear_calls),
            inline_single: false,
        }
    } else if has_appear {
        let appear_calls = build_swift_hook_calls(&screen.on_appear, actions, state_types, ctx)?;
        SwiftStmt::IfElse {
            cond: SwiftExpr::sym("active"),
            then_body: appear_calls,
            else_body: None,
            inline_single: false,
        }
    } else {
        let disappear_calls =
            build_swift_hook_calls(&screen.on_disappear, actions, state_types, ctx)?;
        SwiftStmt::IfElse {
            cond: SwiftExpr::unary("!", SwiftExpr::sym("active")),
            then_body: disappear_calls,
            else_body: None,
            inline_single: false,
        }
    };
    mods.push(SwiftMod::closure(
        "onChange",
        vec![(Some("of"), SwiftExpr::sym("isActive"))],
        Some("_, active".to_string()),
        vec![SwiftBodyItem::stmt(active_stmt)],
    ));
    if has_disappear {
        let calls = build_swift_hook_calls(&screen.on_disappear, actions, state_types, ctx)?;
        mods.push(SwiftMod::closure(
            "onDisappear",
            vec![],
            None,
            vec![SwiftBodyItem::stmt(SwiftStmt::IfElse {
                cond: SwiftExpr::sym("isActive"),
                then_body: calls,
                else_body: None,
                inline_single: false,
            })],
        ));
    }
    Ok(mods)
}

pub(crate) fn build_swift_single_action_call(
    action_name: &str,
    args: &[Expr],
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<Vec<SwiftStmt>, CompileError> {
    let action_decl = actions.get(action_name).copied();
    let is_async =
        action_decl.is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
    let method = swift_action_call_target(ctx.app, ctx.screen, action_name);
    let mut call_args = Vec::with_capacity(args.len());
    for (idx, arg) in args.iter().enumerate() {
        let expected = action_decl
            .and_then(|a| a.params.get(idx))
            .and_then(|p| p.ty.as_ref());
        call_args.push((None, emit_expr_coerced(arg, env, expected, ctx)?));
    }
    let call = SwiftExpr::call(method, call_args);
    if is_async {
        Ok(vec![SwiftStmt::TaskBlock {
            qualified: swift_shadows_concurrency_task(ctx.app),
            body: vec![SwiftStmt::Expr(call.awaited())],
        }])
    } else {
        Ok(vec![SwiftStmt::Expr(call)])
    }
}

pub(crate) fn build_swift_change_modifiers(
    hooks: &[ScreenChangeHookDecl],
    actions: &HashMap<&str, &ActionDecl>,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<Vec<SwiftMod>, CompileError> {
    let mut mods = Vec::with_capacity(hooks.len());
    for hook in hooks {
        let watch_code = emit_expr(&hook.watch, state_types, None, ctx)?;
        let body =
            build_swift_single_action_call(&hook.action, &hook.args, actions, state_types, ctx)?
                .into_iter()
                .map(SwiftBodyItem::stmt)
                .collect();
        mods.push(SwiftMod::closure(
            "onChange",
            vec![(Some("of"), watch_code)],
            Some("_, _".to_string()),
            body,
        ));
    }
    Ok(mods)
}

pub(crate) fn emit_action_method(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    emit_action_method_with_visibility(out, action, state_types, ctx, "private")
}

pub(crate) fn emit_action_method_with_visibility(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
    visibility: &str,
) -> Result<(), CompileError> {
    let is_async = action.is_async() || stmt_contains_async_capability(&action.body);
    let method_name = swift_ident(&action.name);

    let mut env = state_types.clone();
    let mut local_names: Vec<&str> = ctx.local_names.to_vec();
    let mut params_swift = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = swift_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        env.insert(param.name.as_str(), p_ty.clone());
        local_names.push(param.name.as_str());
        params_swift.push(format!("_ {p_ident}: {}", swift_type(&p_ty)));
    }
    let body_ctx = EmitCtx {
        local_names: &local_names,
        ..*ctx
    };

    if is_async {
        out.push_str("    @MainActor\n");
        let _ = writeln!(
            out,
            "    {visibility} func {method_name}({}) async {{",
            params_swift.join(", ")
        );
    } else {
        let _ = writeln!(
            out,
            "    {visibility} func {method_name}({}) {{",
            params_swift.join(", ")
        );
    }

    if stmt_uses_viewport(&action.body) {
        out.push_str("        let refinelViewportWidth = refinelViewportWidthState\n");
        out.push_str("        let refinelViewportHeight = refinelViewportHeightState\n");
        out.push_str("        let _ = (refinelViewportWidth, refinelViewportHeight)\n");
    }
    let stmts = lower_stmt(&action.body, state_types, &env, &body_ctx)?;
    for s in stmts {
        s.render(out, 2);
    }
    out.push_str("    }\n");
    Ok(())
}

pub(crate) fn lower_stmt(
    stmt: &Stmt,
    state_types: &HashMap<&str, ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<Vec<SwiftStmt>, CompileError> {
    match stmt {
        Stmt::Do { stmts, .. } => {
            let mut out = Vec::new();
            for s in stmts {
                out.extend(lower_stmt(s, state_types, env, ctx)?);
            }
            Ok(out)
        }
        Stmt::Set { target, value, .. } => {
            let target_ident = swift_ident(target);
            let expected = state_types.get(target.as_str());
            let val_code = emit_expr_coerced(value, env, expected, ctx)?;
            Ok(vec![SwiftStmt::Assign {
                target: SwiftExpr::sym(target_ident),
                op: "=",
                value: val_code,
            }])
        }
        Stmt::Await { expr, .. } => {
            let no_auto = EmitCtx {
                auto_await: false,
                ..*ctx
            };
            let code = emit_expr(expr, env, None, &no_auto)?;
            let is_sync_cap = matches!(
                expr,
                Expr::CallCapability { capability, .. } if !capability_is_async(capability)
            );
            Ok(vec![SwiftStmt::Expr(if is_sync_cap {
                code
            } else {
                code.awaited()
            })])
        }
        Stmt::Animate { node_id, .. } => Ok(vec![SwiftStmt::Assign {
            target: SwiftExpr::sym("__refinelMotionReplay").subscript(vec![
                (None, SwiftExpr::LitStr(node_id.clone())),
                (Some("default"), SwiftExpr::LitInt(0)),
            ]),
            op: "+=",
            value: SwiftExpr::LitInt(1),
        }]),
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
            let case_name = route_case_name(screen);
            let route_expr = if args.is_empty() {
                SwiftExpr::dot_case_dyn(case_name)
            } else {
                let mut rendered_args = Vec::with_capacity(args.len());
                for (param, arg) in target_screen.params.iter().zip(args.iter()) {
                    let arg_code = emit_expr_coerced(arg, env, Some(&param.ty), ctx)?;
                    rendered_args.push((swift_ident(&param.name), arg_code));
                }
                SwiftExpr::RecordCall {
                    callee: format!(".{case_name}"),
                    fields: rendered_args,
                }
            };
            let store_receiver = if ctx.screen.is_some() {
                "refinelStore"
            } else {
                "self"
            };
            Ok(vec![
                SwiftStmt::Expr(
                    SwiftExpr::sym(store_receiver).method(method, vec![(None, route_expr)]),
                ),
                SwiftStmt::Return(None),
            ])
        }
        Stmt::Back { .. } => {
            let store_receiver = if ctx.screen.is_some() {
                "refinelStore"
            } else {
                "self"
            };
            Ok(vec![
                SwiftStmt::Expr(SwiftExpr::sym(store_receiver).method("back", vec![])),
                SwiftStmt::Return(None),
            ])
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), ctx)?;
            let then_body = lower_stmt(then_branch, state_types, env, ctx)?;
            let else_body = match else_branch {
                Some(eb) => Some(lower_stmt(eb, state_types, env, ctx)?),
                None => None,
            };
            Ok(vec![SwiftStmt::IfElse {
                cond: cond_code,
                then_body,
                else_body,
                inline_single: false,
            }])
        }
        Stmt::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut local_names: Vec<&str> = ctx.local_names.to_vec();
            let mut block_body = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ident = swift_ident(&b.name);
                let cur_ctx = EmitCtx {
                    local_names: &local_names,
                    ..*ctx
                };
                let inferred = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let val_code = emit_expr(&b.value, &local_env, inferred.as_ref(), &cur_ctx)?;
                block_body.push(SwiftStmt::Let {
                    name: b_ident,
                    ty: None,
                    value: val_code,
                });
                if let Some(ty) = inferred {
                    local_env.insert(b.name.as_str(), ty);
                }
                local_names.push(b.name.as_str());
            }
            let body_ctx = EmitCtx {
                local_names: &local_names,
                ..*ctx
            };
            block_body.extend(lower_stmt(body, state_types, &local_env, &body_ctx)?);
            Ok(vec![SwiftStmt::DoBlock(block_body)])
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, scrut_ty.as_ref(), ctx)?;
            let mut cases = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = env.clone();
                let mut arm_locals: Vec<&str> = ctx.local_names.to_vec();
                let case_pat =
                    emit_swift_pattern(&arm.pattern, scrut_ty.as_ref(), &mut arm_env, ctx.app);
                let mut case_body = Vec::new();
                if let Some(bound_name) = swift_pattern_binding_name(&arm.pattern) {
                    case_body.push(SwiftStmt::Discard(SwiftExpr::sym(swift_ident(bound_name))));
                    arm_locals.push(bound_name);
                }
                let arm_ctx = EmitCtx {
                    local_names: &arm_locals,
                    ..*ctx
                };
                case_body.extend(lower_stmt(&arm.body, state_types, &arm_env, &arm_ctx)?);
                cases.push((case_pat, case_body));
            }
            Ok(vec![SwiftStmt::Switch {
                scrutinee: scrut_code,
                cases,
            }])
        }
        Stmt::Expr(expr) => match expr {
            Expr::CallCapability { capability, .. } => {
                let no_auto = EmitCtx {
                    auto_await: false,
                    ..*ctx
                };
                let code = emit_expr(expr, env, None, &no_auto)?;
                Ok(vec![SwiftStmt::Expr(if capability_is_async(capability) {
                    code.awaited()
                } else {
                    code
                })])
            }
            _ => Ok(vec![SwiftStmt::Discard(emit_expr(expr, env, None, ctx)?)]),
        },
    }
}
