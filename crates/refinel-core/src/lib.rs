pub mod animation;
pub mod ast;
pub mod component;
pub mod components;
pub mod document;
pub mod icons;
pub mod interaction;
pub mod printer;
pub mod rewrite;
pub mod runtime;
pub mod schema;
pub mod sem_ir;
pub mod sexpr;
pub mod shadow;
pub mod span;
pub mod target;
pub mod target_support;
pub mod verify;
pub mod view_ir;

pub use animation::{
    AnimationEasing, AnimationFrame, AnimationKeyframe, AnimationLoop, AnimationPreset,
    AnimationSpec, CUSTOM_ANIMATE_KEYWORD, CubicBezier, MAX_KEYFRAMES, MAX_OFFSET_PX, MAX_SCALE,
    format_decimal, format_keyframes, parse_keyframes,
};
pub use ast::{
    AlignAnchor, App, AssetDecl, AssetKind, AxisAlign, BUILTIN_PURE_FUNCTIONS, ComponentArg,
    ComponentDecl, ComponentInstance, ComponentParam, ComponentParamKind, DerivedDecl, EnumDecl,
    EnumVariant, FnDecl, FnParam, ForLoop, FunctionScope, GradientColor, GradientStop, ImportDecl,
    InteractionQueryKind, InteractionTargetSet, LinearGradient, MainAxisJustify, ParseError,
    RadialGradient, RecordDecl, RecordField, ScreenChangeHookDecl, ScreenHookDecl, ScreenHookKind,
    ScrollAxis, TextWrap, TickDecl, TickMode, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR,
    ViewStateOverride, app_uses_viewport, collect_animation_trigger_targets,
    collect_expr_interaction_targets, collect_view_interaction_targets,
    expr_uses_interaction_query, expr_uses_viewport, gradient_unit_points, is_builtin_pure_fn,
    is_viewport_var, parse_animation_trigger_keyword, parse_app, parse_aspect_ratio_str,
    parse_styles_from_source, screen_actions_or_ticks_use_viewport, screen_has_animation_trigger,
    screen_uses_viewport, stmt_uses_viewport, strip_state_branch_suffix, topo_sort_deriveds,
    view_has_animation_trigger, view_has_animation_trigger_event, view_uses_viewport,
};
pub use component::build_component_preview_app;
pub use components::{
    LoadedComponent, ResolvedApp, SourceSegment, default_component_file_path,
    normalize_import_path, parse_component_param_kind, remove_component_source,
    render_component_spec, resolve_app, resolve_app_from_path, upsert_component_source,
    validate_component_spec,
};
pub use document::{AssetSpec, DerivedSpec, NodeStateSpec};
pub use icons::{
    IconEntry, IconPath, IconShape, LucideIcon, canonical_icon_name, expand_icon_path,
    is_known_icon, known_icons, lookup_icon, lookup_lucide_icon, normalize_icon_name, search_icons,
};
pub use interaction::{
    ControlInteraction, clamp_iso_date, compute_slider_value, compute_stepper_next_value,
    truncate_text_scalars,
};
pub use rewrite::{
    DECOMPOSABLE_VIEW_KINDS, ProjectRewriteResult, RemoveTarget, RenameTarget, RewriteError,
    RewriteOp, UpsertTarget, apply_and_verify, apply_rewrite_to_project,
    apply_rewrite_to_project_in_screen, apply_rewrite_to_project_scoped, apply_rewrite_with_app,
    apply_rewrite_with_app_in_screen, apply_rewrites, is_decomposable_view_kind,
    parse_scoped_node_id,
};
pub use runtime::{
    AssetSnapshot, CapabilityCallRecord, CapabilityHost, ColorPair, ColorTokenSnapshot,
    ComponentParamSummary, ComponentSummary, DEFAULT_VIEWPORT_HEIGHT, DEFAULT_VIEWPORT_WIDTH,
    InteractionState, MockCapabilityHost, NodePatch, NumberTokenSnapshot, PropProvenance,
    RenderDiff, RenderNode, RenderNodeState, ResolvedGradientStop, ResolvedIconShape, ResolvedProp,
    ResolvedPropValue, Runtime, RuntimeError, RuntimeSnapshot, RuntimeValue, ScreenSummary,
    TokensSnapshot, clamp_to_int32, compute_token_usage_counts, eval_pure_function,
    format_expanded_icon_path, generate_uuid_v4, http_invalid_url_result, http_ok_result,
    http_request_failed_result, is_allowed_external_url, refinel_round,
    render_detached_node_from_source, resolve_icon_shapes,
};
pub use schema::{IGNORES_SAFE_AREA_KEYWORDS, TEXT_TRANSFORM_KEYWORDS, apply_text_transform};
pub use sem_ir::{
    SemBuiltin, SemCmpKind, SemCmpOp, SemExpr, SemFloatBinOp, SemIntBinOp, SemLogicOp, lower_expr,
    lower_expr_coerced,
};
pub use sexpr::{SExpr, SExprKind, parse_sexpr};
pub use shadow::{
    SHADOW_BLUR_RADIUS, SHADOW_MAX_STRENGTH, SHADOW_OFFSET_Y, shadow_alpha, shadow_strength,
};
pub use span::{LineCol, Span, span_to_line_col};
pub use target::{CompileError, CompiledBundle, CompilerRegistry, TargetCompiler, TargetId};
pub use target_support::{TargetSupport, prop_target_support};
pub use verify::{
    CapabilitySignature, Diagnostic, Severity, VerifyReport, capability_supported_on,
    expr_contains_any_capability, expr_contains_async_capability, infer_expr_type,
    is_valid_iso_date, known_capabilities, lookup_capability, stmt_contains_any_capability,
    stmt_contains_async_capability, validate_asset_path, verify_app, verify_app_for_target,
    verify_source, verify_source_for_target,
};
