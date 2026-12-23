# GPUI Studio UI テストスクリプト リファレンス

`REFINEL_UI_TEST_SCRIPT` に渡す JSON ファイルの仕様。ルートはステップオブジェクトの JSON 配列で、各オブジェクトに `"action"` を指定する。

実装元: `crates/refinel-studio/src/ui_test.rs` / `crates/refinel-studio/src/studio_view.rs`

`REFINEL_UI_TEST_SCRIPT` が設定されると `StudioStorage` のディスク読み書きは自動的に無効化され、決定論的に実行される。

## 最小テンプレート

`.agents/skills/testing/scripts/run-studio-ui-test.sh` を使う場合、`__CAPTURE_BIN__` と `__OUT_DIR__` が自動展開される。

```json
[
  {"action": "wait_connected", "timeout_ms": 8000},
  {"action": "resize_window", "width": 920, "height": 620},
  {"action": "set_theme", "mode": "light"},
  {"action": "wait_settled", "min_frames": 15, "extra_ms": 250},
  {"action": "capture_sck", "capture_bin": "__CAPTURE_BIN__", "out": "__OUT_DIR__/01-light-run.png"},

  {"action": "set_edit_mode", "enabled": true},
  {"action": "select_node", "node_id": "title"},
  {"action": "set_theme", "mode": "dark"},
  {"action": "wait_settled", "min_frames": 15, "extra_ms": 250},
  {"action": "capture_sck", "capture_bin": "__CAPTURE_BIN__", "out": "__OUT_DIR__/02-dark-edit.png"},

  {"action": "exit"}
]
```

## アクション一覧

### 待機・終了・同期

| action | パラメータ | 説明 |
| --- | --- | --- |
| `wait_connected` | `timeout_ms` 既定 `8000` | 最初のスナップショット受信を待つ |
| `wait_settled` | `min_frames` 既定 `15`, `extra_ms` 既定 `200` | モーション停止と描画完了を待つ。`capture_sck` の直前に必須 |
| `wait_chat_idle` | `timeout_ms` 既定 `8000` | AI チャット応答の完了を待つ |
| `wait_variants` | `active` 既定 `true`, `timeout_ms` 既定 `8000` | 比較モードの有効・無効切り替わりを待つ |
| `signal_and_wait` | `ready_file`, `continue_file`, `timeout_ms` 既定 `15000` | 外部プロセス連携用にファイル作成して再開を待つ |
| `exit` | なし | ウィンドウを閉じてプロセスを終了する |

### ウィンドウ・テーマ・レイアウト

| action | パラメータ | 説明 |
| --- | --- | --- |
| `resize_window` | `width` 既定 `920`, `height` 既定 `620` | ウィンドウサイズを変更する |
| `set_theme` | `mode`: `"light"` / `"dark"` / `"system"` | 外観テーマを切り替える |
| `set_presentation` | `mode`: `"popover"` / `"side_panel"` | インスペクタの表示方式を切り替える |
| `set_chat_presentation` | `mode`: `"popover"` / `"side_panel"` | チャットパネルの表示方式を切り替える |
| `set_right_dock_tab` | `tab`: `"edit"` / `"chat"` | 右側ドックの表示タブを切り替える |

AIチャットは常に右側ドックに表示され、編集とチャットがタブを共有します。表示タブを指定するときは `set_right_dock_tab` を使います。

### 編集モード・選択・インスペクタ

| action | パラメータ | 説明 |
| --- | --- | --- |
| `set_edit_mode` | `enabled` bool | ピン留め編集モードを切り替える |
| `select_node` | `node_id` string または `null` | 対象ノードを選択または解除する |
| `set_left_drawer` | `drawer`: `"none"` / `"screens"` / `"components"` / `"styles"` / `"theme"` / `"assets"` | 左ツールバーのドロワーを開閉する |
| `select_edit_pane` | `pane`: `"element"` / `"style"` / `"theme"` / `"assets"` | 互換エイリアス。`"style"` / `"theme"` / `"assets"` は左ドロワーを開く |
| `select_style` | `style` 例 `"subtitle"` | 左のスタイルドロワーを開いて共通スタイルを選択する |
| `select_category` | `category`: `"text"` / `"appearance"` / `"layout"` / `"motion"` | インスペクタのタブを切り替える |
| `expand_color_picker` | `prop` 例 `"color"`, `"bg"` | 指定プロパティのカラーピッカーを開く |
| `expand_theme_color` | `token` 例 `"primary"`, `mode`: `"light"` / `"dark"` | テーマ画面で指定トークンのカラーピッカーを開く |
| `expand_font_menu` | `open` bool | フォント選択ドロワーを開閉する |
| `expand_icon_menu` | `open` bool | アイコン検索ドロワーを開閉する |
| `scroll_inspector` | `offset_y` f32 | インスペクタを縦スクロールする |
| `focus_inspector_input` | `key` 例 `"num:title:size"` | インスペクタ内の入力欄にフォーカスする |
| `open_context_menu` | `node_id` | 指定ノード上でコンテキストメニューを開く |
| `close_context_menu` | なし | コンテキストメニューを閉じる |

### 動きの編集

| action | パラメータ | 説明 |
| --- | --- | --- |
| `select_motion_keyframe` | `index` | 選択中ノードのカスタムキーフレームを選択する |
| `add_motion_keyframe` | なし | 選択中のキーフレームの隣に補間キーフレームを追加する |
| `remove_motion_keyframe` | なし | 選択中の内部キーフレームを削除する |
| `convert_motion_to_custom` | なし | 選択中ノードのモーションを編集可能なカスタムキーフレームへ変換する |
| `set_motion_curve` | `x1`, `y1`, `x2`, `y2` | 選択中ノードのイージングカーブを設定する |
| `toggle_animation_pause` | なし | プレビューの一時停止と再開を切り替える |
| `replay_animation` | なし | 選択中ノードのアニメーションを最初から再生する |

### AI チャット・設定・入力

| action | パラメータ | 説明 |
| --- | --- | --- |
| `set_ai_settings_open` | `open` bool | AI 設定画面を開閉する |
| `scroll_chat` | `offset_y` f32 | チャット一覧を縦スクロールする |
| `set_input_text` | `target`, `text`, `focus` 既定 `true` | 入力欄に文字列を設定する |
| `send_chat` | `prompt` | チャットプロンプトを送信する |

`set_input_text` の `target` に指定できる値:
- `"chat"`, `"node_ai"`, `"cli_command"`, `"cli_resume"`, `"ai_model"`, `"ai_api_key"`, `"ai_base_url"`
- キャンバス上の入力欄: `"tf:<screen>:<node_id>"` 例 `"tf:main:task_input"`
- キャンバス上のインラインテキスト編集: `"inline"`
- インスペクタ入力欄のキー 例 `"num:title:size"`

### アプリ状態・直接編集

| action | パラメータ | 説明 |
| --- | --- | --- |
| `set_state` | `name`, `value` | ランタイム state 変数を更新する |
| `invoke_action` | `name`, `times` 既定 `1` | `.rfl` のアクションを実行する |
| `commit_edit` | `ops` `RewriteOp` 配列 | 構造書き換えをコミットする |

### macOS ネイティブ入力シミュレーション

| action | パラメータ | 説明 |
| --- | --- | --- |
| `simulate_modifiers` | `alt` bool | Option キー押下状態を送信する |
| `simulate_click_node` | `node_id`, `alt` bool | ノード中央への左クリックを送信する |
| `simulate_double_click_node` | `node_id`, `alt` bool | ノード中央へのダブルクリックを送信する |
| `simulate_click_point` | `x`, `y` | コンテンツ左上からの座標（ポイント）を左クリックする |
| `simulate_drag_point` | `x1`, `y1`, `x2`, `y2` | コンテンツ左上からの座標間をドラッグする |
| `simulate_spacing_handle` | `kind` `"padding"` / `"gap"`, `mode` `"hover"` / `"drag_hold"` / `"release"`, `dx`, `dy` | 余白ハンドル操作を送信する |
| `simulate_enter_key` | なし | Return キー押下を送信する |
| `restart_studio` | なし | 再ビルドと再起動を開発用ランチャーへ通知する |
| `simulate_scroll_font_drawer` | `target` `"font_drawer"` / `"inspector"`, `delta_y`, `y_fraction`, `steps` | ホイールスクロールを送信する |

### アサーション

一致しない場合は `[ui-test] ASSERTION FAILED:` を出力して終了コード `1` で即時終了する。

| action | パラメータ | 説明 |
| --- | --- | --- |
| `assert_state` | `is_option_held`, `is_edit_mode`, `selected_node_id`, `inline_edit_node_id`, `inline_edit_text`, `count`, `tasks_len`, `draft_title`, `error_message`, `input_target`, `input_text`, `window_width`, `window_height`, `toast`, `animation_paused`, `motion_animate`, `motion_keyframe_count`, `motion_selected_keyframe`, `motion_keyframes`, `motion_easing` | 指定した項目のみ検証する |
| `assert_node_size` | `node_id`, `width`, `height`, `tolerance` 既定 `0.5` | ノードの描画サイズを検証する |
| `assert_font_drawer_scroll` | `min_font_scroll_y`, `max_font_scroll_y`, `min_inspector_scroll_y`, `max_inspector_scroll_y` | フォントドロワーとインスペクタのスクロール位置を検証する |

### スクリーンショット撮影

| action | パラメータ | 説明 |
| --- | --- | --- |
| `capture_sck` | `capture_bin`, `out` | `scripts/ui_test_capture.swift` またはコンパイル済みバイナリで対象ウィンドウを 2x Retina PNG で保存する |
