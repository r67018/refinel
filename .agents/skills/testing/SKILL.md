---
name: testing
description: >-
  Run automated tests, static checks, and mandatory real-app UI screenshot
  verification for Refinel. Use whenever implementing, modifying, or testing
  features, bug fixes, or UI changes across Rust crates, GPUI Studio, SwiftUI,
  Android, or AOT compilation targets.
---

# テストと実アプリ画面確認

Refinel の機能実装・修正後に実行するテストと画面確認の標準手順。

## 基本ルール

- 変更範囲に対応する自動テストと静的チェックを実行する
- UI に関わる機能・レイアウト・見た目・インタラクションを変更した場合は、自動テストだけで完了とせず、必ず実際のアプリを起動してスクリーンショットを撮影し、画像を直接確認する
- スクリーンショットを撮影できなかった、または画像を確認できなかった場合は成功とみなさず、原因を明記して報告する
- テスト用の JSON スクリプトやスクリーンショット画像は `/tmp` 配下に出力し、リポジトリ内に一時ファイルを残さない

## ビルド環境の分離

worktree を並列に開発・検証するため、Cargo のビルド成果物とロックを worktree ごとに分ける。

- Cargo は worktree のルートで `nix develop --command cargo` により実行し、既定の `<worktree>/target` を使う。`CARGO_TARGET_DIR` をメインの worktree や別の worktree の `target` に向けない。
- `CARGO_HOME` も切り替えない。既定の `$HOME/.cargo` を使い、コマンドごとに `/tmp/cargo-home` などを指定して同じ target の成果物を作り直さない。
- worktree ごとに target が独立しているため、別 worktree のテストや検証は同時に実行してよい。同じ worktree 内では Cargo が自動的に直列化する。
- `Blocking waiting for file lock on build directory` が出た場合は、`lsof <worktree>/target/debug/.cargo-lock` でロック保持者とその作業ディレクトリを確認する。別の worktree のプロセスが保持しているなら共有 target を使っていないか確認して直す。他のセッションのプロセスは勝手に停止しない。
- Studio を手動起動する場合もその worktree の target を使う。共有の `CARGO_TARGET_DIR` が設定されている場合は解除してから `./scripts/dev-studio.sh studio <file> --port 4190` を実行する。

## 1. 自動テストと静的チェック

`cargo` コマンドは必ずリポジトリルートで `nix develop --command` を付けて実行する。devShell が `rustc`、`cargo`、`rustfmt`、`clippy` を提供する。

### Rust ワークスペース `crates/*`

```sh
nix develop --command cargo clippy --workspace --all-targets -- -D warnings
nix develop --command cargo build --workspace
nix develop --command cargo test --workspace
```

### コンポーネント単位の個別検証

特定コンポーネントのみ修正した場合は、他のコンポーネントの契約テストを実行せず、対象コンポーネントだけ Runtime・SwiftUI `swiftc`・Compose `kotlinc` で検証できる。

```sh
./scripts/test-component.sh --list
./scripts/test-component.sh button
./scripts/test-component.sh date-picker zstack if
```

直接 Cargo を指定する場合、`if` と `for` は `contract::r#if` と `contract::r#for` を指定する:

```sh
nix develop --command cargo test -p refinel-codegen --test contract_tests -- --exact contract::<component>
```

Compose / SwiftUI のネイティブ検証は既定で必須。ツールチェーン欠落時に明示的にスキップする場合のみ `REFINEL_ALLOW_SKIP_NATIVE_TESTS=1` を付ける。

### 3環境・5描画実装のヘッドレスパリティ検証

Studio GPUI・SwiftUI codegen（macOS / Mac Catalyst）・Compose codegen・Swift `RefinelDevKit`・Android `RefinelDevKit` の一括検証は次で実行する。

```sh
nix develop --command cargo test -p refinel-parity
```

`catalyst_and_devkit_parity` が Tier A/B の座標・ID・状態一致、Catalyst の `RefinelAppStore` アクション／画面遷移、`examples/visual_parity.rfl` の4画面を自動 Tier B で検証する。

### 視覚検証用の代表画面 `examples/visual_parity.rfl`

ライト／ダーク両テーマで非スクロール表示を確認する代表4画面（`SurfaceAndType` / `InteractiveControls` / `LayoutAndGrid` / `RtlAndModal`）を持つ。Studio の UI テストでは `select_screen` で各画面へ切り替えて撮影する。SwiftUI ホストでは一時コピーを `refinel dev` に渡して `CounterDevApp --ws-url` を起動する。

```sh
cp examples/visual_parity.rfl /tmp/refinel-visual-parity.rfl
target/debug/refinel verify examples/visual_parity.rfl --target swiftui
target/debug/refinel verify examples/visual_parity.rfl --target compose
```

### `.rfl` サンプルと CLI 検証

```sh
nix develop --command cargo run -p refinel-cli -- verify examples/counter.rfl
nix develop --command cargo run -p refinel-cli -- verify examples/tasks.rfl
```

ターゲット固有の変更時は `--target <swiftui|compose>` と `compile` の出力確認も行う。

### Swift `swift/RefinelDevKit` / `swift/CounterRelease`

```sh
cd swift/RefinelDevKit && swift build -Xswiftc -warnings-as-errors && swift test -Xswiftc -warnings-as-errors
```

iOS 向け描画や共有ビューを変更した場合は iOS Simulator ビルドも確認する。

```sh
cd swift/RefinelDevKit && xcodebuild -scheme RefinelDevKit -destination 'generic/platform=iOS Simulator' build OTHER_SWIFT_FLAGS="-warnings-as-errors"
```

`refinel-codegen` や `swift/CounterRelease` を変更した場合はリリース用パッケージも確認する。

```sh
cd swift/CounterRelease && swift build -Xswiftc -warnings-as-errors
cd swift/CounterRelease && xcodebuild -scheme CounterRelease -destination 'generic/platform=iOS Simulator' build OTHER_SWIFT_FLAGS="-warnings-as-errors"
```

### Android `android/RefinelDevKit`

Android ランタイムを変更し、環境に Gradle と Android SDK がある場合はユニットテストを実行する。

```sh
cd android/RefinelDevKit && gradle :refinel-devkit:testDebugUnitTest
```

## 2. UI 変更時の実アプリスクリーンショット確認

UI に関わる変更では、変更対象のアプリを実際に起動してスクリーンショットを撮影し、すべての画像を画像閲覧ツールで目視確認する。

### GPUI Dev Studio `crates/refinel-studio`

`refinel-studio` には環境変数 `REFINEL_UI_TEST_SCRIPT` で動作する自動 UI テストドライバと、`scripts/ui_test_capture.swift` による macOS ScreenCaptureKit 2x Retina 撮影機構が組み込まれている。

1. 確認したい UI 状態と撮影ステップを定義した JSON スクリプトを `/tmp` に作成する。全アクション仕様とテンプレートは [references/ui-test-script.md](./references/ui-test-script.md) を参照する。
2. スクリプトの先頭には `wait_connected`、各 `capture_sck` の直前には `wait_settled`、末尾には `exit` を必ず入れる。
3. 付属ヘルパーでビルド・隔離起動・アサーション・撮影を実行する。

```sh
.agents/skills/testing/scripts/run-studio-ui-test.sh examples/counter.rfl /tmp/ui-test.json
```

- ヘルパーは元の `.rfl` を一時ディレクトリにコピーして起動し、`REFINEL_CONFIG_DIR` / `REFINEL_DATA_DIR` / `REFINEL_CACHE_DIR` も隔離するため、リポジトリやユーザー設定を汚さない
- JSON 内の `"capture_bin": "__CAPTURE_BIN__"` と `"out": "__OUT_DIR__/shot.png"` はヘルパーが自動で実パスへ展開する
- 見た目やレイアウトを変更した場合は、必要に応じて Light / Dark の両テーマ、Popover / SidePanel の両方、狭幅ウィンドウの状態も撮影する
- ヘルパーを使わず直接実行する場合は `REFINEL_UI_TEST_SCRIPT=<script.json> target/debug/refinel studio <tmp.rfl> --port 0` を使用する

### SwiftUI macOS ホスト `swift/RefinelDevKit`

1. 一時コピーした `.rfl` に対して開発サーバをバックグラウンド起動する。

```sh
cp examples/counter.rfl /tmp/refinel-swiftui-test.rfl
target/debug/refinel dev /tmp/refinel-swiftui-test.rfl --port 4199 &
DEV_PID=$!
```

2. 必要に応じて UI テスト環境変数を指定して `CounterDevApp` を起動する。
   - `REFINEL_UI_TEST_SCHEME`: `light` または `dark`

```sh
cd swift/RefinelDevKit
REFINEL_UI_TEST_SCHEME=dark \
  swift run CounterDevApp --ws-url ws://127.0.0.1:4199/ws &
APP_PID=$!
```

3. 描画が安定したら `scripts/ui_test_capture.swift` で撮影する。

```sh
swift scripts/ui_test_capture.swift --pid "$APP_PID" --out /tmp/refinel-ui-test/swiftui.png
```

4. 撮影後に `APP_PID` と `DEV_PID` を確実に停止する。

## 3. 画像確認チェックリスト

撮影したすべての PNG ファイルを実際に開き、以下を確認する。

- 変更・追加した UI と状態変化が意図どおりに描画されていること
- テキスト切れ、要素の重なり、領域外へのはみ出し、不自然な折り返しがないこと
- `AGENTS.md` の UI デザイン原則を満たしていること
  - 要素を線で囲んでいないこと
  - メインの文章の下にサブの文章を書いていないこと
  - 文字と同じ色の背景色を使っていないこと
  - Lisp 風の DSL、S 式、内部ツール名、内部キーワード記法が画面に表示されていないこと
  - 不要な適用ボタンや保存ボタンが増えていないこと
- Light / Dark いずれのテーマでもコントラストと視認性が十分であること

問題を見つけた場合はコードを修正し、自動テストとスクリーンショット撮影をやり直して解消を確認する。

## 4. 完了前チェック

- テスト中に起動したバックグラウンドプロセスが残っていないことを確認する
- `git status` で一時ファイルや `examples/*.rfl` への意図しない変更が残っていないことを確認する
- macOS の画面収録権限不足などで撮影に失敗した場合は回避や推測をせず、発生したエラー内容をそのまま報告する
