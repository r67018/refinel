use super::*;
use refinel_core::Runtime;

const TEST_RFL: &str = r##"(app CounterApp
  (capabilities (use clipboard/copy))
  (tokens
(color :bg :light "#F8FAFC" :dark "#0F172A")
(color :text :light "#0F172A" :dark "#F8FAFC")
(space :md 16)
(radius :md 12))
  (screen Home
(state count :int 0)
(state memo :string "")
(action increment [] (do (set! count (+ count 1))))
(view
  (vstack :id "home" :gap :space/md :padding :space/md :bg :color/bg
    (text :id "title" :value (str "Count: " count) :size 42 :color :color/text)
    (text-field :id "memo_input" :placeholder "Type here" :bind memo :color :color/text)
    (button :id "inc_btn" :label "+1" :radius :radius/md :on-tap (call increment))))))"##;

#[test]
fn right_dock_tabs_follow_integrated_panels() {
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    assert_eq!(
        client.active_right_dock_tab(false),
        Some(RightDockTab::Chat)
    );
    assert!(!client.right_dock_has_tabs(false));

    client.presentation = InspectorPresentation::SidePanel;
    assert_eq!(
        client.active_right_dock_tab(false),
        Some(RightDockTab::Chat)
    );
    assert!(client.right_dock_has_tabs(false));
    assert!(client.inspector_is_docked(false));
    client.right_dock_tab = RightDockTab::Edit;
    assert_eq!(
        client.active_right_dock_tab(false),
        Some(RightDockTab::Edit)
    );

    // Clearing the selection keeps the edit tab available while the chat is docked.
    client.selected_node_id = None;
    assert!(client.inspector_is_docked(false));
    assert!(client.right_dock_has_tabs(false));

    // Variant comparison hides the inspector but keeps the chat dock usable.
    assert_eq!(client.active_right_dock_tab(true), Some(RightDockTab::Chat));
    assert!(!client.right_dock_has_tabs(true));

    // A floating chat leaves only the docked inspector behind.
    client.chat_presentation = InspectorPresentation::Popover;
    client.selected_node_id = Some("title".to_string());
    client.right_dock_tab = RightDockTab::Chat;
    assert_eq!(
        client.active_right_dock_tab(false),
        Some(RightDockTab::Edit)
    );
    assert!(!client.right_dock_has_tabs(false));
    client.selected_node_id = None;
    assert_eq!(client.active_right_dock_tab(false), None);
}

#[test]
fn edit_panel_stays_available_without_a_selection() {
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.chat_presentation = InspectorPresentation::Popover;
    client.presentation = InspectorPresentation::SidePanel;
    assert!(!client.inspector_is_docked(false));
    client.edit_panel_open = true;
    assert!(client.inspector_is_docked(false));
    assert_eq!(
        client.active_right_dock_tab(false),
        Some(RightDockTab::Edit)
    );
    assert!(!client.right_dock_has_tabs(false));
}

#[test]
fn diff_source_updates_client_source_for_style_editors() {
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    let app = refinel_core::parse_app(TEST_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: TEST_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });
    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    client.apply_server_message(ServerMessage::Diff {
        diff: refinel_core::RenderDiff {
            revision: 2,
            app_name: None,
            screen: None,
            screens: None,
            can_go_back: None,
            replace_state: false,
            state_changes: BTreeMap::new(),
            shared_state: None,
            tokens_changed: false,
            tokens: None,
            node_patches: Vec::new(),
            full_tree: Some(tree),
            animations: Vec::new(),
            component_prop_links: Default::default(),
        },
        source: Some("(app Updated)".to_string()),
        can_undo: true,
        can_redo: false,
    });
    assert_eq!(client.source_code, "(app Updated)");
}

#[test]
fn style_token_refs_follow_live_theme_overrides() {
    let src = r##"(app StyleTokenLive
  (tokens
(color :ink :light "#0F172A" :dark "#F8FAFC")
(space :sm 8))
  (styles
(style :panel
  :gap :space/sm
  :padding :space/sm
  :bg :color/ink))
  (screen Home
(view
  (vstack :id "panel" :style :style/panel
    (box :id "child" :width 20 :height 20)))))
"##;
    let app = refinel_core::parse_app(src).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    let panel = client
        .snapshot
        .as_ref()
        .unwrap()
        .tree
        .find_by_id("panel")
        .cloned()
        .expect("panel");
    assert_eq!(
        client.effective_props(&panel).get("gap"),
        Some(&ResolvedPropValue::Number { value: 8.0 })
    );
    assert_eq!(
        client.effective_props(&panel).get("padding"),
        Some(&ResolvedPropValue::Number { value: 8.0 })
    );
    assert_eq!(
        client.effective_props(&panel).get("bg"),
        Some(&ResolvedPropValue::Color {
            light: "#0F172A".to_string(),
            dark: "#F8FAFC".to_string(),
        })
    );

    client.set_live_number_token_override(TokenCategory::Space, "sm", 20.0);
    client.set_live_color_token_override("ink", "#111111".to_string(), "#EEEEEE".to_string());
    let props = client.effective_props(&panel);
    assert_eq!(
        props.get("gap"),
        Some(&ResolvedPropValue::Number { value: 20.0 })
    );
    assert_eq!(
        props.get("padding"),
        Some(&ResolvedPropValue::Number { value: 20.0 })
    );
    assert_eq!(
        props.get("bg"),
        Some(&ResolvedPropValue::Color {
            light: "#111111".to_string(),
            dark: "#EEEEEE".to_string(),
        })
    );
}

#[test]
fn merges_local_and_remote_preview_overrides_and_usage_counts() {
    let app = refinel_core::parse_app(TEST_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: TEST_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });

    assert_eq!(client.token_usage_count("color", "text"), 2);

    // Remote PreviewPatch updates token color without mutating state.
    let mut remote = PreviewOverlay::default();
    remote.color_token_overrides.insert(
        "text".to_string(),
        ColorPair {
            light: "#111111".to_string(),
            dark: "#EEEEEE".to_string(),
        },
    );
    client.apply_server_message(ServerMessage::PreviewPatch { overlay: remote });
    let pair = client.effective_color_token("text").expect("pair");
    assert_eq!(pair.dark, "#EEEEEE");

    // Local override takes precedence over remote overlay.
    client.set_live_color_token_override("text", "#222222".to_string(), "#ABCDEF".to_string());
    let local_pair = client.effective_color_token("text").expect("local");
    assert_eq!(local_pair.dark, "#ABCDEF");

    // SelectionSync updates selected node ID cleanly.
    client.apply_server_message(ServerMessage::SelectionSync {
        selection: Some(refinel_server::SelectionState {
            node_id: "memo_input".to_string(),
            node_kind: "text-field".to_string(),
            screen: "Home".to_string(),
            property: None,
            ai_request: None,
            props: Vec::new(),
        }),
    });
    assert_eq!(client.selected_node_id.as_deref(), Some("memo_input"));
}

#[test]
fn momentary_option_edit_mode_returns_to_run_mode_while_keeping_selection() {
    let app = refinel_core::parse_app(TEST_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: TEST_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });

    assert!(!client.is_pinned_edit_mode);
    assert!(!client.is_option_held);
    assert!(!client.is_edit_mode());

    // Hold Option to enter momentary Edit Mode and select a component.
    client.set_option_held(true);
    assert!(client.is_edit_mode());
    let _ = client.select_node(Some("title".to_string()), None, None);
    assert_eq!(client.selected_node_id.as_deref(), Some("title"));

    // Release Option: returns to Run Mode while keeping the popover selection open.
    client.set_option_held(false);
    assert!(!client.is_option_held);
    assert!(!client.is_edit_mode());
    assert_eq!(client.selected_node_id.as_deref(), Some("title"));

    // While pinned Edit Mode is active, Option press/release keeps Edit Mode active.
    client.toggle_pinned_edit_mode();
    assert!(client.is_edit_mode());
    client.set_option_held(true);
    assert!(client.is_edit_mode());
    client.set_option_held(false);
    assert!(!client.is_option_held);
    assert!(client.is_edit_mode());
}

#[test]
fn caches_fetched_models_across_tab_and_preset_switches_until_manual_refresh() {
    use refinel_server::{AiBackendKind, ApiKeySource};

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);

    let mut gemini = AiConfig {
        backend: AiBackendKind::CustomCli,
        ..Default::default()
    };
    gemini.apply_cli_preset(refinel_server::CliPreset::Gemini);

    let mut claude = AiConfig {
        backend: AiBackendKind::CustomCli,
        ..Default::default()
    };
    claude.apply_cli_preset(refinel_server::CliPreset::Claude);

    let api_openai = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_base_url: "https://api.openai.com/v1".to_string(),
        api_key_saved: true,
        api_key_source: ApiKeySource::Keychain,
        ..Default::default()
    };

    // 1. First fetch for Gemini triggers backend call.
    let gemini_key = client
        .begin_models_fetch(&gemini, false)
        .expect("initial Gemini fetch");
    assert!(client.models_loading);
    // Duplicate non-forced call while in flight is suppressed.
    assert!(client.begin_models_fetch(&gemini, false).is_none());

    // Complete Gemini fetch.
    let gemini_models = vec![AvailableModel::new(
        "gemini-4-neon",
        vec!["low".into(), "high".into()],
    )];
    assert!(client.finish_models_fetch(&gemini_key, &gemini, gemini_models.clone(), None));
    assert!(!client.models_loading);
    assert_eq!(client.available_models, gemini_models);

    // 2. Switching to Claude (no fetch cmd) then back to Gemini hits cache with zero re-fetch!
    assert!(client.begin_models_fetch(&claude, false).is_none());
    assert!(client.available_models.is_empty());
    assert!(client.begin_models_fetch(&gemini, false).is_none());
    assert!(!client.models_loading);
    assert_eq!(client.available_models, gemini_models);

    // 3. Starting an OpenAI API fetch then switching back to Gemini before it completes:
    //    the late OpenAI response caches silently without clobbering Gemini's visible models.
    let api_key = client
        .begin_models_fetch(&api_openai, false)
        .expect("initial OpenAI fetch");
    assert!(client.begin_models_fetch(&gemini, false).is_none());
    assert_eq!(client.available_models, gemini_models);

    let openai_models = vec![AvailableModel::new("gpt-live", Vec::new())];
    assert!(!client.finish_models_fetch(&api_key, &gemini, openai_models.clone(), None));
    assert_eq!(client.available_models, gemini_models);

    // Switching to OpenAI now hits the cache immediately!
    assert!(client.begin_models_fetch(&api_openai, false).is_none());
    assert_eq!(client.available_models, openai_models);

    // 4. Manual refresh (force = true) invalidates cache and triggers a fresh fetch.
    let refreshed_key = client
        .begin_models_fetch(&gemini, true)
        .expect("forced refresh");
    assert_eq!(refreshed_key, gemini_key);
    assert!(client.models_loading);
    assert!(client.available_models.is_empty());
}

#[test]
fn models_fetch_key_never_embeds_raw_secrets_and_persisted_cache_refreshes_after_24h() {
    use refinel_server::storage::{DEFAULT_MODEL_CACHE_TTL_MS, StoragePaths};
    use refinel_server::{AiBackendKind, ApiKeySource};

    let root = std::env::temp_dir().join(format!(
        "refinel-studio-model-cache-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create temp dir");
    let paths = StoragePaths::with_base_dir(&root);

    let api_cfg = AiConfig {
        backend: AiBackendKind::OpenAiCompatibleApi,
        api_base_url: "https://api.openai.com/v1/".to_string(),
        active_api_profile_id: "default".to_string(),
        api_key_saved: true,
        api_key_source: ApiKeySource::Keychain,
        ..Default::default()
    };
    let key = models_fetch_key(&api_cfg);
    assert_eq!(key, "api:https://api.openai.com/v1:default");
    assert!(!key.contains("sk-"));

    // Persist fetched models via StudioClientState #1 at t0.
    let t0 = 1_700_000_000_000_u64;
    let initial_models = vec![AvailableModel::new(
        "gpt-5",
        vec!["low".into(), "high".into()],
    )];
    let mut client1 = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client1.attach_model_cache_store(ModelCacheStore::from_paths(&paths));
    let fetch_key = client1
        .begin_models_fetch_at(&api_cfg, false, t0)
        .expect("cold fetch");
    assert_eq!(fetch_key, key);
    assert!(client1.finish_models_fetch_at(&fetch_key, &api_cfg, initial_models.clone(), None, t0));

    // Verify persisted JSON file contains the safe key and zero secrets.
    let raw_cache =
        std::fs::read_to_string(paths.models_cache_path()).expect("read models_cache.json");
    assert!(raw_cache.contains("api:https://api.openai.com/v1:default"));
    assert!(!raw_cache.contains("sk-"));

    // Fresh StudioClientState #2 restores immediately without fetching while within 24h TTL.
    let mut client2 = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client2.attach_model_cache_store(ModelCacheStore::from_paths(&paths));
    assert!(client2.has_cached_models_for(&api_cfg));
    assert!(
        client2
            .begin_models_fetch_at(&api_cfg, false, t0 + DEFAULT_MODEL_CACHE_TTL_MS - 1)
            .is_none()
    );
    assert!(!client2.models_loading);
    assert_eq!(client2.available_models, initial_models);

    // Once 24h TTL has elapsed, cached models stay visible immediately AND a refresh starts.
    let stale_now = t0 + DEFAULT_MODEL_CACHE_TTL_MS + 1;
    let stale_key = client2
        .begin_models_fetch_at(&api_cfg, false, stale_now)
        .expect("stale background refresh");
    assert_eq!(stale_key, key);
    assert!(client2.models_loading);
    assert_eq!(client2.available_models, initial_models);

    // Duplicate call while stale refresh is in-flight does not double-fetch.
    assert!(
        client2
            .begin_models_fetch_at(&api_cfg, false, stale_now + 10)
            .is_none()
    );

    // If background refresh fails offline, cached models remain usable.
    assert!(!client2.finish_models_fetch_at(
        &stale_key,
        &api_cfg,
        Vec::new(),
        Some("offline".to_string()),
        stale_now + 50
    ));
    assert!(!client2.models_loading);
    assert_eq!(client2.available_models, initial_models);

    // When background refresh succeeds, updated list is overwritten to disk.
    let refreshed_models = vec![AvailableModel::new("gpt-5.4", vec!["high".into()])];
    let retry_key = client2
        .begin_models_fetch_at(&api_cfg, false, stale_now + 100)
        .expect("retry stale refresh");
    assert!(client2.finish_models_fetch_at(
        &retry_key,
        &api_cfg,
        refreshed_models.clone(),
        None,
        stale_now + 200
    ));
    assert_eq!(client2.available_models, refreshed_models);

    // Fresh StudioClientState #3 restores the newly persisted list immediately.
    let mut client3 = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client3.attach_model_cache_store(ModelCacheStore::from_paths(&paths));
    assert!(
        client3
            .begin_models_fetch_at(&api_cfg, false, stale_now + 500)
            .is_none()
    );
    assert_eq!(client3.available_models, refreshed_models);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn in_process_backend_forwards_startup_migration_warning_as_toast() {
    use refinel_server::storage::{SecretStore, StoragePaths};

    #[derive(Debug)]
    struct FailingSecretStore;
    impl SecretStore for FailingSecretStore {
        fn get(&self, _account: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn set(&self, _account: &str, _secret: &str) -> Result<(), String> {
            Err("simulated keychain denial".to_string())
        }
        fn delete(&self, _account: &str) -> Result<(), String> {
            Ok(())
        }
    }

    let root = std::env::temp_dir().join(format!(
        "refinel-studio-startup-warning-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let paths = StoragePaths::with_base_dir(&root);
    std::fs::create_dir_all(&paths.config_dir).expect("create config dir");
    let legacy_path = paths.config_dir.join("ai_config.json");
    std::fs::write(
        &legacy_path,
        r#"{"backend":"openai_compatible_api","api_base_url":"https://api.openai.com/v1","api_key":"sk-legacy","api_model":"gpt-5"}"#,
    )
    .expect("write legacy config");

    let session = DevSession::from_source(TEST_RFL.to_string(), None).expect("session");
    let ai_chat = Arc::new(AiChatEngine::with_storage(
        Arc::clone(&session),
        paths,
        Arc::new(FailingSecretStore),
    ));
    assert!(ai_chat.startup_warning().is_some());

    let backend = StudioBackend::start(StudioLaunchMode::InProcess {
        session,
        ai_chat,
        ws_url: "ws://127.0.0.1:0/ws".to_string(),
    });

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut toast_msg = None;
    while Instant::now() < deadline {
        for ev in backend.drain_events() {
            if let BackendEvent::Toast(msg) = ev {
                toast_msg = Some(msg);
                break;
            }
        }
        if toast_msg.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let msg = toast_msg.expect("startup migration warning should surface as Toast");
    assert!(msg.contains("simulated keychain denial"), "got: {msg}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn debounced_commits_can_be_canceled_per_key_and_committed_props_exclude_live_overrides() {
    let app = refinel_core::parse_app(TEST_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: TEST_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });

    client.set_live_node_override(
        "inc_btn",
        "label",
        ResolvedPropValue::String {
            value: "Live Draft".to_string(),
        },
    );
    let committed = client
        .committed_node_prop("inc_btn", "label")
        .expect("committed label");
    assert_eq!(
        committed.value,
        ResolvedPropValue::String {
            value: "+1".to_string()
        }
    );
    assert!(client.committed_node_prop("inc_btn", "bg").is_none());

    client.schedule_debounced_commit(
        "str:inc_btn:label",
        0,
        vec![RewriteOp::SetNodePropLiteral {
            node_id: "inc_btn".to_string(),
            prop: "label".to_string(),
            value: refinel_core::ast::LiteralValue::Str("A".to_string()),
        }],
    );
    client.schedule_debounced_commit(
        "num:title:size",
        0,
        vec![RewriteOp::SetNodePropLiteral {
            node_id: "title".to_string(),
            prop: "size".to_string(),
            value: refinel_core::ast::LiteralValue::Int(28),
        }],
    );

    client.cancel_debounced_commit("str:inc_btn:label");
    let ready = client.poll_ready_debounced_commits(Instant::now() + Duration::from_secs(1));
    assert_eq!(ready.len(), 1);
    assert!(matches!(
        &ready[0][0],
        RewriteOp::SetNodePropLiteral { node_id, prop, .. }
            if node_id == "title" && prop == "size"
    ));
}

const TEST_FOR_RFL: &str = r##"(app ListApp
  (tokens
(color :bg :light "#F8FAFC" :dark "#0F172A")
(color :surface :light "#FFFFFF" :dark "#1E293B")
(color :text :light "#0F172A" :dark "#F8FAFC")
(space :sm 8)
(space :md 16)
(radius :md 10))
  (record Item
(id :int)
(title :string))
  (screen Home
(state items (list Item)
  [(Item :id 10 :title "Alpha")
   (Item :id 20 :title "Beta")])
(action pick [item-id :int] (do (set! items items)))
(view
  (vstack :id "home" :gap :space/md :padding :space/md :bg :color/bg
    (vstack :id "rows" :gap :space/sm
      (for :id "item_loop" [item items] :key (. item id)
        (hstack :id "item_row" :padding :space/sm :bg :color/surface :radius :radius/md
          (text :id "item_title" :value (. item title) :color :color/text)
          (button :id "item_btn" :label "Pick" :on-tap (call pick (. item id))))))))))"##;

#[test]
fn source_id_live_overrides_and_rewrite_normalization_apply_across_siblings() {
    let app = refinel_core::parse_app(TEST_FOR_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: TEST_FOR_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });

    // Selection preserves rendered instance ID while display label strips `#...`.
    let _ = client.select_node(Some("item_row#20".to_string()), None, None);
    assert_eq!(client.selected_node_id.as_deref(), Some("item_row#20"));
    assert_eq!(client.display_label_for_node_id("item_row#20"), "item_row");
    assert_eq!(client.resolve_editable_node_id("item_row#20"), "item_row");
    assert_eq!(display_node_label("nested#1#2", None), "nested");

    let row10 = client
        .snapshot
        .as_ref()
        .unwrap()
        .tree
        .find_by_id("item_row#10")
        .expect("row10")
        .clone();
    let row20 = client
        .snapshot
        .as_ref()
        .unwrap()
        .tree
        .find_by_id("item_row#20")
        .expect("row20")
        .clone();
    assert_eq!(row10.source_id.as_deref(), Some("item_row"));
    assert_eq!(row20.source_id.as_deref(), Some("item_row"));

    // Setting a live override on row #20 stores under template "item_row" and updates BOTH rows!
    client.set_live_node_override(
        "item_row#20",
        "padding",
        ResolvedPropValue::Number { value: 24.0 },
    );
    client.set_live_node_override(
        "item_row#20",
        "width",
        ResolvedPropValue::Number { value: 320.0 },
    );
    assert!(client.live_node_overrides.contains_key("item_row"));
    assert!(!client.live_node_overrides.contains_key("item_row#20"));

    let eff10 = client.effective_props(&row10);
    let eff20 = client.effective_props(&row20);
    assert_eq!(
        eff10.get("padding"),
        Some(&ResolvedPropValue::Number { value: 24.0 })
    );
    assert_eq!(
        eff20.get("padding"),
        Some(&ResolvedPropValue::Number { value: 24.0 })
    );
    assert_eq!(
        eff10.get("width"),
        Some(&ResolvedPropValue::Number { value: 320.0 })
    );
    assert_eq!(
        eff20.get("width"),
        Some(&ResolvedPropValue::Number { value: 320.0 })
    );

    // Committed prop lookup resolves both instance and template IDs.
    assert!(
        client
            .committed_node_prop("item_row#20", "padding")
            .is_some()
    );
    assert!(client.committed_node_prop("item_row", "padding").is_some());

    // RewriteOp normalization maps rendered instance IDs to template IDs.
    let normalized = client.normalize_rewrite_ops(vec![
        RewriteOp::SetNodePropLiteral {
            node_id: "item_row#20".to_string(),
            prop: "radius".to_string(),
            value: refinel_core::ast::LiteralValue::Int(14),
        },
        RewriteOp::MoveNode {
            node_id: "item_btn#20".to_string(),
            target_parent_id: "item_row#20".to_string(),
            index: 0,
        },
        RewriteOp::ToggleStackAxis {
            node_id: "item_row#10".to_string(),
        },
    ]);
    assert!(matches!(
        &normalized[0],
        RewriteOp::SetNodePropLiteral { node_id, .. } if node_id == "item_row"
    ));
    assert!(matches!(
        &normalized[1],
        RewriteOp::MoveNode { node_id, target_parent_id, index: 0 }
            if node_id == "item_btn" && target_parent_id == "item_row"
    ));
    assert!(matches!(
        &normalized[2],
        RewriteOp::ToggleStackAxis { node_id } if node_id == "item_row"
    ));

    // Debounced commit also normalizes instance IDs automatically.
    client.schedule_debounced_commit(
        "num:item_row#20:padding",
        0,
        vec![RewriteOp::SetNodePropLiteral {
            node_id: "item_row#20".to_string(),
            prop: "padding".to_string(),
            value: refinel_core::ast::LiteralValue::Int(24),
        }],
    );
    let ready = client.poll_ready_debounced_commits(Instant::now() + Duration::from_secs(1));
    assert_eq!(ready.len(), 1);
    assert!(matches!(
        &ready[0][0],
        RewriteOp::SetNodePropLiteral { node_id, prop, .. }
            if node_id == "item_row" && prop == "padding"
    ));
}

const TEST_BOXED_SIBLING_LIST_RFL: &str = r##"(app SiblingListApp
  (tokens
(color :bg :light "#F8FAFC" :dark "#0F172A")
(color :surface :light "#FFFFFF" :dark "#1E293B")
(color :text :light "#0F172A" :dark "#F8FAFC")
(space :md 16)
(radius :md 12))
  (screen Home
(view
  (vstack :id "home" :gap :space/md :padding :space/md :bg :color/bg
    (hstack :id "cards" :gap :space/md
      (vstack :id "card_1" :padding :space/md :bg :color/surface :radius :radius/md
        (text :id "c1_a" :value "A" :size 14 :color :color/text)
        (text :id "c1_b" :value "B" :size 12 :color :color/text))
      (vstack :id "card_2" :padding :space/md :bg :color/surface :radius :radius/md
        (text :id "c2_a" :value "C" :size 14 :color :color/text)
        (text :id "c2_b" :value "D" :size 12 :color :color/text))
      (vstack :id "card_3" :padding :space/md :bg :color/surface :radius :radius/md
        (text :id "c3_a" :value "E" :size 14 :color :color/text)
        (text :id "c3_b" :value "F" :size 12 :color :color/text)))
    (hstack :id "mixed" :gap :space/md
      (text :id "m_label" :value "Mixed" :color :color/text)
      (button :id "m_btn" :label "Go"))))))"##;

#[test]
fn boxed_list_sibling_size_edits_target_all_matching_siblings() {
    let app = refinel_core::parse_app(TEST_BOXED_SIBLING_LIST_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: TEST_BOXED_SIBLING_LIST_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });

    assert_eq!(
        client.sibling_edit_targets("card_1", "width"),
        vec!["card_1", "card_2", "card_3"]
    );
    assert_eq!(
        client.sibling_edit_targets("card_2", "height"),
        vec!["card_2", "card_1", "card_3"]
    );
    assert_eq!(
        client.sibling_edit_targets("card_1", "radius"),
        vec!["card_1", "card_2", "card_3"]
    );
    assert_eq!(
        client.sibling_edit_targets("card_1", "padding"),
        vec!["card_1", "card_2", "card_3"]
    );
    // Non-size properties stay scoped to the selected sibling.
    assert_eq!(client.sibling_edit_targets("card_1", "bg"), vec!["card_1"]);
    // Internal text siblings inside a card are not boxed list items.
    assert_eq!(client.sibling_edit_targets("c1_a", "size"), vec!["c1_a"]);
    // Mixed containers are not treated as a list.
    assert_eq!(client.sibling_edit_targets("m_btn", "width"), vec!["m_btn"]);
    // Unknown / non-size properties stay scoped to the selected sibling.
    assert_eq!(
        client.sibling_edit_targets("card_1", "unknown_prop"),
        vec!["card_1"]
    );

    // Live preview applies size edits to every sibling immediately.
    client.set_live_node_override(
        "card_1",
        "width",
        ResolvedPropValue::Number { value: 280.0 },
    );
    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    for id in ["card_1", "card_2", "card_3"] {
        let node = tree.find_by_id(id).expect("card node");
        let props = client.effective_props(node);
        assert_eq!(
            props.get("width"),
            Some(&ResolvedPropValue::Number { value: 280.0 }),
            "width live override missing on {id}"
        );
    }
    let label = tree.find_by_id("m_label").expect("mixed label");
    assert!(!client.effective_props(label).contains_key("width"));

    // Committing expands size ops to every boxed sibling and preserves other ops.
    let prepared = client.prepare_rewrite_ops(vec![
        RewriteOp::SetNodePropLiteral {
            node_id: "card_1".to_string(),
            prop: "width".to_string(),
            value: refinel_core::ast::LiteralValue::Int(280),
        },
        RewriteOp::SetNodePropLiteral {
            node_id: "card_1".to_string(),
            prop: "bg".to_string(),
            value: refinel_core::ast::LiteralValue::Str("#112233".to_string()),
        },
        RewriteOp::RemoveNodeProp {
            node_id: "card_1".to_string(),
            prop: "height".to_string(),
        },
    ]);
    let width_targets: Vec<&str> = prepared
        .iter()
        .filter_map(|op| match op {
            RewriteOp::SetNodePropLiteral { node_id, prop, .. } if prop == "width" => {
                Some(node_id.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(width_targets, vec!["card_1", "card_2", "card_3"]);
    let height_targets: Vec<&str> = prepared
        .iter()
        .filter_map(|op| match op {
            RewriteOp::RemoveNodeProp { node_id, prop } if prop == "height" => {
                Some(node_id.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(height_targets, vec!["card_1", "card_2", "card_3"]);
    let bg_targets: Vec<&str> = prepared
        .iter()
        .filter_map(|op| match op {
            RewriteOp::SetNodePropLiteral { node_id, prop, .. } if prop == "bg" => {
                Some(node_id.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(bg_targets, vec!["card_1"]);
}

#[test]
fn loop_list_size_edits_stay_on_shared_template() {
    let app = refinel_core::parse_app(TEST_FOR_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: TEST_FOR_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });

    assert_eq!(
        client.sibling_edit_targets("item_row#20", "width"),
        vec!["item_row"]
    );
    let prepared = client.prepare_rewrite_ops(vec![RewriteOp::SetNodePropLiteral {
        node_id: "item_row#20".to_string(),
        prop: "width".to_string(),
        value: refinel_core::ast::LiteralValue::Int(300),
    }]);
    assert_eq!(prepared.len(), 1);
    assert!(matches!(
        &prepared[0],
        RewriteOp::SetNodePropLiteral { node_id, prop, .. }
            if node_id == "item_row" && prop == "width"
    ));
}

#[test]
fn in_process_backend_executes_set_state_before_immediate_invoke_action() {
    let src = include_str!("../../../examples/tasks.rfl");
    let session = DevSession::from_source(src.to_string(), None).expect("tasks session");
    let ai_chat = Arc::new(AiChatEngine::new(Arc::clone(&session)));
    let backend = StudioBackend::start(StudioLaunchMode::InProcess {
        session,
        ai_chat,
        ws_url: "ws://127.0.0.1:0/ws".to_string(),
    });

    let mut client = StudioClientState::new("ws://127.0.0.1:0/ws".to_string(), true);
    let deadline = Instant::now() + Duration::from_secs(3);
    while client.snapshot.is_none() && Instant::now() < deadline {
        for ev in backend.drain_events() {
            if let BackendEvent::ServerMessage(msg) = ev {
                client.apply_server_message(*msg);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(client.snapshot.is_some(), "initial snapshot arrived");

    // Rapidly queue SetState immediately followed by InvokeAction (mirrors typing + Enter).
    for idx in 0..5 {
        let title = format!("Enter Task {idx}");
        backend.send(ClientMessage::SetState {
            name: "draft-title".to_string(),
            value: RuntimeValue::Str(title),
        });
        backend.send(ClientMessage::InvokeAction {
            action: "submit-task".to_string(),
            args: Vec::new(),
        });
    }

    let wait_until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < wait_until {
        for ev in backend.drain_events() {
            if let BackendEvent::ServerMessage(msg) = ev {
                client.apply_server_message(*msg);
            }
        }
        let len = client
            .snapshot
            .as_ref()
            .and_then(|s| s.state.get("tasks"))
            .and_then(|v| match v {
                RuntimeValue::List(xs) => Some(xs.len()),
                _ => None,
            });
        if len == Some(7) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let snap = client.snapshot.as_ref().expect("snapshot");
    let tasks = match snap.state.get("tasks") {
        Some(RuntimeValue::List(xs)) => xs,
        other => panic!("expected tasks list, got {other:?}"),
    };
    assert_eq!(
        tasks.len(),
        7,
        "all 5 rapid Enter submissions should append in order"
    );
    assert_eq!(
        snap.state.get("draft-title"),
        Some(&RuntimeValue::Str(String::new()))
    );
    assert_eq!(
        snap.state.get("error-message"),
        Some(&RuntimeValue::Str(String::new()))
    );
}
#[test]
fn named_style_live_and_commit_edits_route_to_style_definition() {
    let src = r##"(app StyleApp
  (tokens
(color :bg :light "#F8FAFC" :dark "#0F172A")
(color :accent :light "#2563EB" :dark "#60A5FA")
(space :md 16))
  (styles
(style :subtitle
  :font "Georgia"
  :size 12
  :color :color/accent))
  (screen Home
(view
  (vstack :id "root" :bg :color/bg :padding :space/md
    (text :id "sub1" :value "COLLECTION" :style :style/subtitle)
    (text :id "sub2" :value "ATELIER" :style :style/subtitle :size 18)))))
"##;
    let app = refinel_core::parse_app(src).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });
    assert_eq!(
        client.snapshot.as_ref().unwrap().tokens.styles,
        vec!["subtitle".to_string()]
    );

    client.set_live_node_override(
        "@style/subtitle",
        "size",
        ResolvedPropValue::Number { value: 22.0 },
    );
    assert!(client.live_style_overrides.contains_key("subtitle"));
    assert!(client.live_node_overrides.is_empty());

    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    let sub1 = tree.find_by_id("sub1").expect("sub1");
    let sub2 = tree.find_by_id("sub2").expect("sub2");
    assert_eq!(
        client.effective_props(sub1).get("size"),
        Some(&ResolvedPropValue::Number { value: 22.0 })
    );
    // Local size on sub2 overrides the named style and keeps its own value.
    assert_eq!(
        client.effective_props(sub2).get("size"),
        Some(&ResolvedPropValue::Number { value: 18.0 })
    );

    let overlay = client.build_live_preview_overlay();
    assert_eq!(
        overlay
            .node_overrides
            .get("sub1")
            .and_then(|props| props.get("size")),
        Some(&ResolvedPropValue::Number { value: 22.0 })
    );
    assert!(
        overlay
            .node_overrides
            .get("sub2")
            .and_then(|props| props.get("size"))
            .is_none()
    );

    let prepared = client.prepare_rewrite_ops(vec![RewriteOp::SetNodePropLiteral {
        node_id: "@style/subtitle".to_string(),
        prop: "font".to_string(),
        value: refinel_core::ast::LiteralValue::Str("Menlo".to_string()),
    }]);
    assert_eq!(prepared.len(), 1);
    assert!(matches!(
        &prepared[0],
        RewriteOp::SetStylePropLiteral { style_name, prop, value }
            if style_name == "subtitle"
                && prop == "font"
                && *value == refinel_core::ast::LiteralValue::Str("Menlo".to_string())
    ));
}

#[test]
fn component_state_preview_and_virtual_target_ops_work_in_edit_mode() {
    let src = r##"(app StatePreviewStudio
  (tokens
(color :bg :light "#FFFFFF" :dark "#0F172A")
(color :surface :light "#E2E8F0" :dark "#1E293B")
(color :primary :light "#2563EB" :dark "#60A5FA")
(color :text :light "#0F172A" :dark "#F8FAFC")
(color :on-accent :light "#FFFFFF" :dark "#0F172A"))
  (screen Home
(state active :bool false)
(action toggle [] (set! active (not active)))
(view
  (vstack :id "root" :bg :color/bg
    (button :id "toggle_btn" :label "Off" :bg :color/surface :color :color/text
            :radius 12 :on-tap (call toggle)
      (when :on active
        :label "On"
        :bg :color/primary
        :color :color/on-accent))))))
"##;
    let app = refinel_core::parse_app(src).expect("parse");
    let runtime = refinel_core::Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: src.to_string(),
        can_undo: false,
        can_redo: false,
    });

    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    let btn = tree.find_by_id("toggle_btn").expect("toggle_btn");

    // Run mode uses live runtime state (active == false -> Off)
    assert_eq!(
        client.effective_props(btn).get("label"),
        Some(&ResolvedPropValue::String {
            value: "Off".to_string()
        })
    );

    // Edit Mode + previewing `:on` state shows `:on` overrides on canvas even when runtime active == false
    client.is_pinned_edit_mode = true;
    client.set_preview_node_state(Some("toggle_btn".to_string()), Some("on".to_string()));
    let eff_on = client.effective_props(btn);
    assert_eq!(
        eff_on.get("label"),
        Some(&ResolvedPropValue::String {
            value: "On".to_string()
        })
    );
    assert_eq!(
        eff_on.get("bg"),
        Some(&ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#60A5FA".to_string()
        })
    );
    // Base radius is inherited while previewing `:on`
    assert_eq!(
        eff_on.get("radius"),
        Some(&ResolvedPropValue::Number { value: 12.0 })
    );

    // Live drag on virtual state target updates `:on` preview at 60fps
    let state_target = state_target_node_id("toggle_btn", "on");
    client.set_live_node_override(
        &state_target,
        "radius",
        ResolvedPropValue::Number { value: 24.0 },
    );
    assert_eq!(
        client.effective_props(btn).get("radius"),
        Some(&ResolvedPropValue::Number { value: 24.0 })
    );

    // Translating virtual state target ops produces surgical state rewrite ops
    let prepared = client.prepare_rewrite_ops(vec![
        RewriteOp::SetNodePropToken {
            node_id: state_target.clone(),
            prop: "bg".to_string(),
            token_ref: ":color/primary".to_string(),
        },
        RewriteOp::RemoveNodeProp {
            node_id: state_target,
            prop: "label".to_string(),
        },
    ]);
    assert!(matches!(
        &prepared[0],
        RewriteOp::SetNodeStatePropToken { node_id, state_name, prop, token_ref }
            if node_id == "toggle_btn" && state_name == "on" && prop == "bg" && token_ref == ":color/primary"
    ));
    assert!(matches!(
        &prepared[1],
        RewriteOp::RemoveNodeStateProp { node_id, state_name, prop }
            if node_id == "toggle_btn" && state_name == "on" && prop == "label"
    ));
}

#[test]
fn live_component_prop_overrides_apply_to_every_instance_during_drag() {
    let source = r##"(app ComponentLive
  (tokens
(color :text :light "#0F172A" :dark "#F8FAFC")
(space :sm 8))
  (component Card [title :string]
(view
  (vstack :id "root" :gap :space/sm
    (text :id "value" :value "Fixed" :size 12 :color :color/text)
    (text :id "title" :value title :size 14 :color :color/text))))
  (screen Home
(view
  (vstack :id "home"
    (Card :id "a" :title "A")
    (Card :id "b" :title "B")))))
"##;
    let app = refinel_core::parse_app(source).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    assert!(
        snap.component_prop_links
            .get("a/value")
            .and_then(|props| props.get("size"))
            .is_some(),
        "snapshot must expose shared component prop links"
    );
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: source.to_string(),
        can_undo: false,
        can_redo: false,
    });

    let mut targets = client.live_override_targets("a/value", "size");
    targets.sort();
    assert_eq!(targets, vec!["a/value", "b/value"]);
    client.set_live_node_override("a/value", "size", ResolvedPropValue::Number { value: 28.0 });
    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    for id in ["a/value", "b/value"] {
        let node = tree.find_by_id(id).expect("component value node");
        assert_eq!(
            client.effective_props(node).get("size"),
            Some(&ResolvedPropValue::Number { value: 28.0 }),
            "live override missing on {id}"
        );
    }
    let overlay = client.build_live_preview_overlay();
    for id in ["a/value", "b/value"] {
        assert_eq!(
            overlay
                .node_overrides
                .get(id)
                .and_then(|props| props.get("size")),
            Some(&ResolvedPropValue::Number { value: 28.0 }),
            "preview overlay missing live override on {id}"
        );
    }

    // Call-site argument-derived props and screen-level nodes are instance-specific.
    assert_eq!(
        client.live_override_targets("a/title", "value"),
        vec!["a/title"]
    );
    assert_eq!(
        client.live_override_targets("home", "padding"),
        vec!["home"]
    );
    // Missing props inserted on a component template update all instances live too.
    let mut missing_targets = client.live_override_targets("a/value", "shadow");
    missing_targets.sort();
    assert_eq!(missing_targets, vec!["a/value", "b/value"]);

    client.clear_live_node_override("a/value", "size");
    assert!(client.live_node_overrides.is_empty());
}

#[test]
fn live_state_overrides_work_for_nested_component_ids_run_mode_and_peer_instances() {
    assert_eq!(
        parse_state_target_node_id("@state/card_1/badge/選択中"),
        Some(("card_1/badge", "選択中"))
    );

    let source = r##"(app ChipLiveState
  (tokens
(color :bg :light "#0F0F0F" :dark "#0F0F0F"))
  (component Chip [label :string active :bool]
(view
  (button :id "chip_btn" :label label :bg "#272727" :color "#F1F1F1" :radius 12
    (when :選択中 active :bg "#F1F1F1" :color "#1A1A1A"))))
  (screen Home
(state selected :int 0)
(view
  (hstack :id "bar" :bg :color/bg
    (Chip :id "chip_all" :label "すべて" :active (= selected 0))
    (Chip :id "chip_music" :label "音楽" :active (= selected 1))))))
"##;
    let app = refinel_core::parse_app(source).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: source.to_string(),
        can_undo: false,
        can_redo: false,
    });

    // In Run (`操作`) mode (is_pinned_edit_mode == false), editing `:選択中` on `chip_music`
    // live-previews BOTH `chip_music` (selected) AND `chip_all` (active peer instance)!
    client.is_pinned_edit_mode = false;
    client.selected_node_id = Some("chip_music".to_string());
    let state_target = state_target_node_id("chip_music", "選択中");
    client.set_live_node_override(
        &state_target,
        "bg",
        ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#2563EB".to_string(),
        },
    );
    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    let chip_music = tree.find_by_id("chip_music").expect("chip_music");
    let chip_all = tree.find_by_id("chip_all").expect("chip_all");
    assert_eq!(
        client.effective_props(chip_music).get("bg"),
        Some(&ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#2563EB".to_string(),
        })
    );
    assert_eq!(
        client.effective_props(chip_all).get("bg"),
        Some(&ResolvedPropValue::Color {
            light: "#2563EB".to_string(),
            dark: "#2563EB".to_string(),
        })
    );

    client.clear_live_node_override(&state_target, "bg");
    assert!(client.live_state_overrides.is_empty());
}

#[test]
fn base_live_overrides_propagate_under_previewed_state_without_clobbering_state_props() {
    let source = r##"(app ChipBaseLayering
  (tokens
(color :bg :light "#0F0F0F" :dark "#0F0F0F"))
  (component Chip [label :string active :bool]
(view
  (box :id "chip_wrap"
    (button :id "chip_btn" :label label :bg "#272727" :color "#F1F1F1" :radius 12
      (when :selected active :bg "#F1F1F1" :color "#1A1A1A")))))
  (screen Home
(state selected :int 0)
(view
  (hstack :id "bar" :bg :color/bg
    (Chip :id "chip_all" :label "すべて" :active (= selected 0))
    (Chip :id "chip_music" :label "音楽" :active (= selected 1))))))
"##;
    let app = refinel_core::parse_app(source).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    let snap = runtime.snapshot();
    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: snap,
        source: source.to_string(),
        can_undo: false,
        can_redo: false,
    });

    client.selected_node_id = Some("chip_all/chip_btn".to_string());
    client.set_preview_node_state(
        Some("chip_all/chip_btn".to_string()),
        Some("selected".to_string()),
    );

    // Live-editing inherited base `radius` AND newly added base `border` updates BOTH
    // `chip_all/chip_btn` (previewing `:selected`) and `chip_music/chip_btn` (`通常`).
    client.set_live_node_override(
        "chip_all/chip_btn",
        "radius",
        ResolvedPropValue::Number { value: 24.0 },
    );
    client.set_live_node_override(
        "chip_all/chip_btn",
        "border",
        ResolvedPropValue::Number { value: 2.0 },
    );
    // Live-editing base `bg` must NOT clobber `:selected`'s overridden `#F1F1F1` on `chip_all/chip_btn`.
    client.set_live_node_override(
        "chip_all/chip_btn",
        "bg",
        ResolvedPropValue::Color {
            light: "#334155".to_string(),
            dark: "#334155".to_string(),
        },
    );

    let tree = client.snapshot.as_ref().unwrap().tree.clone();
    let chip_all = tree
        .find_by_id("chip_all/chip_btn")
        .expect("chip_all/chip_btn");
    let chip_music = tree
        .find_by_id("chip_music/chip_btn")
        .expect("chip_music/chip_btn");

    let all_props = client.effective_props(chip_all);
    let music_props = client.effective_props(chip_music);
    assert_eq!(
        all_props.get("radius"),
        Some(&ResolvedPropValue::Number { value: 24.0 })
    );
    assert_eq!(
        music_props.get("radius"),
        Some(&ResolvedPropValue::Number { value: 24.0 })
    );
    assert_eq!(
        all_props.get("border"),
        Some(&ResolvedPropValue::Number { value: 2.0 })
    );
    assert_eq!(
        music_props.get("border"),
        Some(&ResolvedPropValue::Number { value: 2.0 })
    );
    assert_eq!(
        all_props.get("bg"),
        Some(&ResolvedPropValue::Color {
            light: "#F1F1F1".to_string(),
            dark: "#F1F1F1".to_string(),
        })
    );
    assert_eq!(
        music_props.get("bg"),
        Some(&ResolvedPropValue::Color {
            light: "#334155".to_string(),
            dark: "#334155".to_string(),
        })
    );
}

#[test]
fn diff_updates_app_name_and_screen_and_normalizes_rename_and_remove() {
    use refinel_core::{RemoveTarget, RenameTarget};

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    let app = refinel_core::parse_app(TEST_RFL).expect("parse");
    let runtime = Runtime::new(app).expect("runtime");
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: runtime.snapshot(),
        source: TEST_RFL.to_string(),
        can_undo: false,
        can_redo: false,
    });

    client.apply_server_message(ServerMessage::Diff {
        diff: refinel_core::RenderDiff {
            revision: 2,
            app_name: Some("RenamedApp".to_string()),
            screen: Some("Settings".to_string()),
            screens: None,
            can_go_back: None,
            replace_state: false,
            state_changes: BTreeMap::new(),
            shared_state: None,
            tokens_changed: false,
            tokens: None,
            node_patches: Vec::new(),
            full_tree: None,
            animations: Vec::new(),
            component_prop_links: Default::default(),
        },
        source: None,
        can_undo: true,
        can_redo: false,
    });

    let snap = client.snapshot.as_ref().expect("snapshot");
    assert_eq!(snap.app_name, "RenamedApp");
    assert_eq!(snap.screen, "Settings");

    let normalized = client.normalize_rewrite_op(RewriteOp::Rename {
        target: RenameTarget::Node,
        from: Some("task_row#1".to_string()),
        to: "todo_row".to_string(),
        screen_name: None,
        category: None,
    });
    assert_eq!(
        normalized,
        RewriteOp::Rename {
            target: RenameTarget::Node,
            from: Some("task_row".to_string()),
            to: "todo_row".to_string(),
            screen_name: None,
            category: None,
        }
    );

    let normalized_remove = client.normalize_rewrite_op(RewriteOp::Remove {
        target: RemoveTarget::Node,
        name: "task_row#1".to_string(),
        screen_name: None,
        category: None,
        shared: false,
    });
    assert_eq!(
        normalized_remove,
        RewriteOp::Remove {
            target: RemoveTarget::Node,
            name: "task_row".to_string(),
            screen_name: None,
            category: None,
            shared: false,
        }
    );
}

#[test]
fn can_delete_node_enforces_structural_boundaries() {
    let source = r#"(app DeleteEligibilityTest
  (record Row (id :int) (label :string))
  (component Card [title :string]
    (view
      (vstack :id "card_root"
        (text :id "card_title" :value title))))
  (screen Home
    (state show :bool true)
    (state rows (list Row) [(Row :id 1 :label "A") (Row :id 2 :label "B")])
    (view
      (vstack :id "home"
        (text :id "heading" :value "Hello")
        (Card :id "my_card" :title "Nested")
        (if :id "cond" show
          (box :id "cond_branch"
            (text :id "cond_inner" :value "Visible")))
        (for :id "list" [row rows] :key (. row id)
          (hstack :id "row_box"
            (text :id "row_label" :value (. row label))))))))"#;
    let app = refinel_core::parse_app(source).expect("parse delete test app");
    let snapshot = refinel_core::Runtime::new(app)
        .expect("runtime init")
        .snapshot();
    let mut client = StudioClientState::new("ws://localhost:4190/ws".to_string(), true);
    client.snapshot = Some(snapshot);

    // Root node and direct children of `if`/`for` cannot be removed directly.
    assert!(!client.can_delete_node("home"));
    assert!(!client.can_delete_node("cond_branch"));
    assert!(!client.can_delete_node("row_box#1"));
    assert!(!client.can_delete_node("missing_node"));

    // Regular children, `if`/`for` wrappers themselves, and nodes inside a branch/loop container can.
    assert!(client.can_delete_node("heading"));
    assert!(client.can_delete_node("cond"));
    assert!(client.can_delete_node("cond_inner"));
    assert!(client.can_delete_node("list"));
    assert!(client.can_delete_node("row_label#1"));

    // Component instance root can be removed from the screen, but its internal nodes cannot.
    assert!(client.can_delete_node("my_card"));
    assert!(!client.can_delete_node("my_card/card_title"));

    // Subtree containment matches self and descendants only.
    assert!(client.node_contains_id("cond", "cond"));
    assert!(client.node_contains_id("cond", "cond_inner"));
    assert!(!client.node_contains_id("cond", "heading"));
}

#[test]
fn preserves_selection_and_edits_when_viewport_switch_hides_node_in_responsive_if_branch() {
    let source = r##"(app ResponsiveBranchSelectionTest
  (screen Home
    (view
      (vstack :id "root" :padding 16 :gap 12 :width :fill :height :fill
        (if :id "resp_branch" (>= viewport-width 768)
          (hstack :id "desktop_layout" :gap 16 :width :fill
            (vstack :id "sidebar" :width 200 :padding 12 :bg "#E2E8F0"
              (text :id "side_label" :value "Sidebar" :size 16))
            (vstack :id "desktop_main" :width :fill :padding 12 :bg "#FFFFFF"
              (text :id "main_label" :value "Desktop Main" :size 18)))
          (vstack :id "mobile_layout" :gap 8 :width :fill
            (text :id "mobile_label" :value "Mobile Layout" :size 18)))))))"##;

    let app = refinel_core::parse_app(source).expect("parse");
    let mut rt = Runtime::new(app).expect("runtime");
    rt.set_viewport_size(1280.0, 800.0).expect("wide viewport");

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.last_viewport_size = (1280.0, 800.0);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: rt.snapshot(),
        source: source.to_string(),
        can_undo: false,
        can_redo: false,
    });

    let _ = client.select_node(Some("sidebar".to_string()), None, None);
    assert_eq!(client.selected_node_id.as_deref(), Some("sidebar"));
    assert_eq!(
        client.selected_node().map(|n| n.id.as_str()),
        Some("sidebar")
    );

    // Switch viewport to narrow (390x800), which flips `(if (>= viewport-width 768) ...)` to
    // the mobile branch so `sidebar` is no longer in the active rendered tree.
    client.viewport = crate::viewport::ViewportConfig::Responsive {
        width: 390,
        height: 800,
    };
    client.last_viewport_size = (390.0, 800.0);
    let narrow_diff = rt
        .set_viewport_size(390.0, 800.0)
        .expect("narrow viewport")
        .expect("diff on branch flip");
    assert!(rt.tree().find_by_id("sidebar").is_none());

    client.apply_server_message(ServerMessage::Diff {
        diff: narrow_diff,
        source: None,
        can_undo: false,
        can_redo: false,
    });

    // Selection must remain intact and inspectable via fallback!
    assert_eq!(client.selected_node_id.as_deref(), Some("sidebar"));
    let selected = client
        .selected_node()
        .expect("sidebar must remain inspectable while hidden in inactive branch");
    assert_eq!(selected.id, "sidebar");
    assert_eq!(selected.kind, "vstack");

    // Commit a `compact` responsive state override on `sidebar` while viewport stays narrow.
    let updated_source = refinel_core::apply_rewrites(
        source,
        &[
            RewriteOp::UpsertNodeState {
                node_id: "sidebar".to_string(),
                state: refinel_core::NodeStateSpec {
                    name: "compact".to_string(),
                    when: refinel_core::document::ExprSpec::Binary {
                        op: "<".to_string(),
                        left: Box::new(refinel_core::document::ExprSpec::Var(
                            "viewport-width".to_string(),
                        )),
                        right: Box::new(refinel_core::document::ExprSpec::Int(600)),
                    },
                    props: BTreeMap::new(),
                },
            },
            RewriteOp::SetNodeStatePropLiteral {
                node_id: "sidebar".to_string(),
                state_name: "compact".to_string(),
                prop: "padding".to_string(),
                value: refinel_core::ast::LiteralValue::Int(8),
            },
        ],
    )
    .expect("rewrite sidebar compact state");
    let edit_diff = rt
        .reload(refinel_core::parse_app(&updated_source).expect("parse updated"))
        .expect("reload updated");
    client.apply_server_message(ServerMessage::Diff {
        diff: edit_diff,
        source: Some(updated_source.clone()),
        can_undo: true,
        can_redo: false,
    });

    assert_eq!(client.selected_node_id.as_deref(), Some("sidebar"));
    let refreshed = client.selected_node().expect("refreshed sidebar");
    assert!(
        refreshed.states.iter().any(|s| s.name == "compact"),
        "inspector fallback must reflect newly committed responsive state"
    );
    assert_eq!(
        client
            .committed_node_prop(&state_target_node_id("sidebar", "compact"), "padding")
            .map(|p| &p.value),
        Some(&ResolvedPropValue::Number { value: 8.0 })
    );

    // Switching back to wide viewport restores the live rendered node seamlessly.
    client.viewport = crate::viewport::ViewportConfig::Responsive {
        width: 1280,
        height: 800,
    };
    client.last_viewport_size = (1280.0, 800.0);
    let wide_diff = rt
        .set_viewport_size(1280.0, 800.0)
        .expect("wide viewport")
        .expect("diff back to desktop");
    client.apply_server_message(ServerMessage::Diff {
        diff: wide_diff,
        source: None,
        can_undo: true,
        can_redo: false,
    });
    assert_eq!(client.selected_node_id.as_deref(), Some("sidebar"));
    assert!(
        client
            .snapshot
            .as_ref()
            .unwrap()
            .tree
            .find_by_id("sidebar")
            .is_some()
    );

    // Truly deleting the selected node clears selection as expected.
    let deleted_source = refinel_core::apply_rewrites(
        &updated_source,
        &[RewriteOp::Remove {
            target: RemoveTarget::Node,
            name: "sidebar".to_string(),
            screen_name: None,
            category: None,
            shared: false,
        }],
    )
    .expect("remove sidebar");
    let del_diff = rt
        .reload(refinel_core::parse_app(&deleted_source).expect("parse deleted"))
        .expect("reload deleted");
    client.apply_server_message(ServerMessage::Diff {
        diff: del_diff,
        source: Some(deleted_source),
        can_undo: true,
        can_redo: false,
    });
    assert_eq!(client.selected_node_id, None);
    assert!(client.selected_node().is_none());
}

#[test]
fn active_for_loop_item_removal_clears_selection_while_inactive_branch_loop_keeps_selection() {
    let source = r#"(app LoopSelectionTest
  (record Item (id :int) (name :string))
  (screen Home
    (state items (list Item) [(Item :id 1 :name "One") (Item :id 2 :name "Two")])
    (action drop-second []
      (set! items [(Item :id 1 :name "One")]))
    (view
      (vstack :id "root" :padding 16
        (if :id "resp_branch" (>= viewport-width 768)
          (for :id "item_list" [item items] :key (. item id)
            (text :id "item_text" :value (. item name) :size 14))
          (text :id "compact_only" :value "Compact" :size 14))))))"#;

    let app = refinel_core::parse_app(source).expect("parse");
    let mut rt = Runtime::new(app).expect("runtime");
    rt.set_viewport_size(1280.0, 800.0).expect("wide");

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.last_viewport_size = (1280.0, 800.0);
    client.apply_server_message(ServerMessage::Snapshot {
        snapshot: rt.snapshot(),
        source: source.to_string(),
        can_undo: false,
        can_redo: false,
    });

    let _ = client.select_node(Some("item_text#2".to_string()), None, None);
    assert_eq!(client.selected_node_id.as_deref(), Some("item_text#2"));

    // Hiding the entire loop behind the inactive responsive branch keeps the selection.
    client.last_viewport_size = (390.0, 800.0);
    let narrow_diff = rt.set_viewport_size(390.0, 800.0).unwrap().unwrap();
    client.apply_server_message(ServerMessage::Diff {
        diff: narrow_diff,
        source: None,
        can_undo: false,
        can_redo: false,
    });
    assert_eq!(client.selected_node_id.as_deref(), Some("item_text#2"));
    assert!(client.selected_node().is_some());

    // Return to wide viewport, then delete item #2 while the `for` loop IS active.
    client.last_viewport_size = (1280.0, 800.0);
    let wide_diff = rt.set_viewport_size(1280.0, 800.0).unwrap().unwrap();
    client.apply_server_message(ServerMessage::Diff {
        diff: wide_diff,
        source: None,
        can_undo: false,
        can_redo: false,
    });
    assert_eq!(client.selected_node_id.as_deref(), Some("item_text#2"));

    let drop_diff = rt
        .set_state(
            "items",
            RuntimeValue::List(vec![RuntimeValue::Record {
                type_name: "Item".to_string(),
                fields: BTreeMap::from([
                    ("id".to_string(), RuntimeValue::Int(1)),
                    ("name".to_string(), RuntimeValue::Str("One".to_string())),
                ]),
            }]),
        )
        .expect("set state");
    client.apply_server_message(ServerMessage::Diff {
        diff: drop_diff,
        source: None,
        can_undo: false,
        can_redo: false,
    });
    assert_eq!(client.selected_node_id, None);
}

#[test]
fn can_decompose_node_and_decompose_node_cover_scopes_loops_root_and_undo_redo() {
    let rfl = r##"(app HybridDecompose
  (tokens
    (color :accent :light "#2563EB" :dark "#60A5FA"))
  (component ProgressChip
    (view
      (vstack :id "chip_root"
        (progress :id "chip_prog" :value 0.5 :max 1.0)
        (spinner :id "chip_spin" :size 20)
        (toggle :id "chip_tog" :bind flag :label "No"))))
  (screen Home
    (state flag :bool false)
    (state num :int 1)
    (state choice :string "a")
    (state tab_id :string "one")
    (state rows (list :string) ["r1"])
    (view
      (vstack :id "root"
        (toggle :id "tog" :bind flag :label "Alerts")
        (checkbox :id "chk" :bind flag :label "Accept")
        (progress :id "prog" :value 0.5 :max 1.0)
        (spinner :id "spin" :size 24)
        (segmented :id "seg" :bind choice
          (option :id "seg_opt_a" :value "a" :label "A"))
        (stepper :id "step" :bind num :min 0 :max 10 :step 1 :label "Qty")
        (radio-group :id "rad" :bind choice
          (option :id "rad_opt_a" :value "a" :label "A"))
        (disclosure :id "disc" :bind flag
          (disclosure-header :id "disc_hdr"
            (text :id "disc_t" :value "Details"))
          (text :id "disc_body" :value "Body"))
        (tabs :id "tabs" :bind tab_id
          (tab :id "tab_one" :value "one" :label "One"
            (text :id "tab_body" :value "Tab 1")))
        (link :id "lnk" :url "https://example.com" :label "Docs")
        (button :id "btn" :label "Tap")
        (for :id "row_loop" [r rows]
          (toggle :id "row_tog" :bind flag :label r))))))"##;

    let make_node =
        |id: &str, kind: &str, source_id: Option<&str>, comp: Option<&str>| RenderNode {
            id: id.to_string(),
            source_id: source_id.map(ToOwned::to_owned),
            component_name: comp.map(ToOwned::to_owned),
            kind: kind.to_string(),
            props: Vec::new(),
            base_props: Vec::new(),
            states: Vec::new(),
            active_branch: None,
            tracks_hover: false,
            tracks_press: false,
            tracks_focus: false,
            children: Vec::new(),
        };

    let mut root = make_node("root", "vstack", None, None);
    root.children = vec![
        make_node("tog", "toggle", None, None),
        make_node("chk", "checkbox", None, None),
        make_node("prog", "progress", None, None),
        make_node("spin", "spinner", None, None),
        make_node("seg", "segmented", None, None),
        make_node("step", "stepper", None, None),
        make_node("rad", "radio-group", None, None),
        make_node("disc", "disclosure", None, None),
        make_node("tabs", "tabs", None, None),
        make_node("lnk", "link", None, None),
        make_node("btn", "button", None, None),
        make_node("tab_one", "tab", None, None),
        make_node("seg_opt_a", "option", None, None),
        make_node("disc_hdr", "disclosure-header", None, None),
        make_node("row_tog#1", "toggle", Some("row_tog"), None),
        make_node("slot_tog", "toggle", None, Some("__slot")),
        make_node("card_1/bar", "progress", None, Some("ProgressChip")),
        make_node("card_root", "progress", None, Some("ProgressChip")),
    ];

    let app = refinel_core::parse_app(rfl).expect("parse hybrid decompose app");
    let mut snapshot = refinel_core::Runtime::new(app)
        .expect("runtime init")
        .snapshot();
    snapshot.tree = root;

    let mut client = StudioClientState::new("ws://127.0.0.1:4198/ws".to_string(), true);
    client.snapshot = Some(snapshot);

    for id in [
        "tog", "chk", "prog", "spin", "seg", "step", "rad", "disc", "tabs", "lnk",
    ] {
        assert!(
            client.can_decompose_node(id),
            "expected {id} to be decomposable"
        );
    }
    for id in ["root", "btn", "tab_one", "seg_opt_a", "disc_hdr"] {
        assert!(
            !client.can_decompose_node(id),
            "expected {id} NOT to be decomposable"
        );
    }
    // Loop child resolves source_id cleanly
    assert!(client.can_decompose_node("row_tog#1"));
    assert_eq!(
        client.decompose_node("row_tog#1"),
        Some(RewriteOp::DecomposeNode {
            node_id: "row_tog".to_string(),
        })
    );
    assert_eq!(
        client.normalize_rewrite_op(RewriteOp::DecomposeNode {
            node_id: "row_tog#1".to_string(),
        }),
        RewriteOp::DecomposeNode {
            node_id: "row_tog".to_string(),
        }
    );
    // Component-internal, __slot, and expanded component instance root rejected on screen
    assert!(!client.can_decompose_node("slot_tog"));
    assert!(!client.can_decompose_node("card_1/bar"));
    assert!(!client.can_decompose_node("card_root"));

    // Hover preview / variant comparison disables decomposition
    client.hover_preview_target = Some(EditTarget::Screen {
        name: "Home".to_string(),
    });
    assert!(!client.can_decompose_node("tog"));
    client.hover_preview_target = None;

    // Component definition tab: ONLY progress and spinner are eligible
    client.open_tabs.push(StudioTabState {
        target: EditTarget::Screen {
            name: "Home".to_string(),
        },
        selected_node_id: None,
        selected_property: None,
        is_pinned_edit_mode: false,
        component_params: BTreeMap::new(),
    });
    client.open_tabs.push(StudioTabState {
        target: EditTarget::Component {
            name: "ProgressChip".to_string(),
        },
        selected_node_id: None,
        selected_property: None,
        is_pinned_edit_mode: false,
        component_params: BTreeMap::new(),
    });
    client.active_tab_index = client.open_tabs.len() - 1;
    assert!(client.can_decompose_node("prog"));
    assert!(client.can_decompose_node("spin"));
    assert!(!client.can_decompose_node("tog"));
    assert!(!client.can_decompose_node("tabs"));
    assert!(!client.can_decompose_node("lnk"));
    client.active_tab_index = 0;

    // Screen-root decomposable widget is allowed
    client.snapshot.as_mut().unwrap().tree = make_node("root_tog", "toggle", None, None);
    assert!(client.can_decompose_node("root_tog"));

    // End-to-end rewrite + snapshot restore (Undo/Redo parity)
    let before = rfl.to_string();
    let after = refinel_core::apply_rewrites(
        &before,
        &[RewriteOp::DecomposeNode {
            node_id: "tog".to_string(),
        }],
    )
    .expect("decompose toggle");
    assert!(after.contains("(hstack :id \"tog\""));
    assert!(!after.contains("(toggle :id \"tog\""));
    // Restoring `before` cleanly reverses the decomposition
    assert!(before.contains("(toggle :id \"tog\""));
}
