# refinel

Direct-editable app development platform built around a single OS-agnostic S-expression intermediate representation. One `.rfl` file serves as the canonical source written by structured AI editing tools and desktop developer tools, and as the AOT compilation source for zero-dependency native macOS/Apple and Android apps.

## Repository Layout

| Path | Role |
| --- | --- |
| `crates/refinel-core` | OS-agnostic S-expression parser, target-aware static verifier, abstract `:icon/*` registry, span-preserving structural rewriter, runtime interpreter, token usage counter, and compiler registry |
| `crates/refinel-target-swiftui` | Independent SwiftUI compiler emitting pure Apple platform Swift files with SF Symbols |
| `crates/refinel-target-compose` | Independent Android Jetpack Compose compiler emitting unstyled Foundation Kotlin files with Material Symbols |
| `crates/refinel-server` | WebSocket live sync server, 60fps `PreviewPatch` relay, bidirectional `SelectionSync`, drag-time AI lock, monotonic revision guard, unified Undo/Redo, Comparison Mode coordinator, built-in `AiChatEngine`, and MCP JSON-RPC 2.0 server |
| `crates/refinel-studio` | Cross-platform Rust GPUI desktop Dev Studio with native CoreText/DirectWrite/Parley typography, Lucide vector icons, floating/inset Inspector, layout editing, In-App AI Chat, and Comparison Mode; strictly dev-only and never linked into compiled release apps |
| `crates/refinel-cli` | `refinel` CLI binary |
| `swift/RefinelDevKit` | Run-only macOS and iOS SwiftUI live preview runtime with SF Symbols `:icon/*` rendering, 60fps `PreviewPatch` sync, and `CounterDevApp` |
| `android/RefinelDevKit` | Run-only Android Jetpack Compose live preview runtime library and `sample-counter` dev app with OkHttp WebSocket sync, 60fps `PreviewPatch` rendering, Material Symbols `:icon/*` icons, and zero phone HUD or editing UI |
| `swift/CounterRelease` | Pure zero-dependency SwiftUI verification package built from compiled output |
| `examples/counter.rfl` | Counter example with light/dark tokens, `text-field`, conditional view, and `clipboard/copy` |
| `examples/components.rfl` | Inline user-defined component example |
| `examples/imported_components.rfl` | Component files split into `examples/components/stat_card.rfl` and imported with `(import ...)` |

## Requirements

- Nix with flakes enabled, or a Rust 2024 toolchain
- Swift 6 and Xcode for macOS and iOS Simulator builds
- Android Studio or Gradle with JDK 17 for building `android/RefinelDevKit`

Rust のコマンドはリポジトリルートで `nix develop --command cargo ...` として devShell 経由で実行する。direnv を導入している場合は `.envrc` により devShell が自動で読み込まれる。

## Quick Start

### 1. Verify the example source

```sh
nix develop --command cargo run -p refinel-cli -- verify examples/counter.rfl
nix develop --command cargo run -p refinel-cli -- verify examples/counter.rfl --target swiftui
```

Pass `--target` with `swiftui` or `compose` to enforce target-specific capability support. Add `--json` for machine-readable diagnostics.

### 2. Launch GPUI Dev Studio

Start GPUI Dev Studio with an in-process zero-hop `DevSession` plus live WebSocket and MCP HTTP endpoints in one command, or pass `--ws-url` to attach to an existing server:

```sh
nix develop --command cargo run -p refinel-cli -- studio examples/counter.rfl --port 4190
nix develop --command cargo run -p refinel-cli -- studio --ws-url ws://127.0.0.1:4190/ws
```

`refinel preview` and `refinel gui` are aliases for `refinel studio`. Endpoints exposed while running:

- `ws://127.0.0.1:4190/ws` for live state, diffs, 60fps `PreviewPatch` relay, `SelectionSync`, drag lock, Undo/Redo, comparison variants, and capability calls
- `http://127.0.0.1:4190/mcp` for HTTP JSON-RPC MCP requests
- `http://127.0.0.1:4190/health` for health checks

Key GPUI Studio capabilities:

- Switch between Run Mode and Edit Mode by holding `Option`, pressing `Cmd+E`, clicking the corner HUD pill, or right-clicking any canvas element and choosing Edit
- Inspect via a draggable floating popover beside the selected element, switchable to an inset side panel docked inside the window without changing the window size
- Search and place from the bundled Lucide icon catalog (1,848 icons with Japanese keyword search) and design motion in the 動き tab: start from a preset, convert it into editable keyframes, drag the easing curve, tune timing and loop, and replay or pause the live preview
- Edit typography and colors live at 60fps across preset and custom OS fonts, weights, sizes, abstract `:icon/*` icons, and theme tokens showing active `Light`/`Dark` mode and affected usage count
- Set text wrapping per text element from the Inspector or with `:wrap` (`:wrap`, `:nowrap`, or `:ellipsis`); Studio, live runtimes, and all compiled targets honor the setting
- Size elements relative to their parent with percentage `:width` / `:height` values such as `50%`; Studio's Inspector provides a points/percentage unit switch with a live slider, and live runtimes plus all compiled targets honor the setting
- Edit layouts visually: drag on-canvas container `:padding` and `:gap` handles, toggle `vstack` and `hstack` axes, and drag-and-drop nodes to reorder or move across stacks with safety checks
- Stream live `PreviewPatch` updates at 60fps to connected iOS and Android devices while holding a drag lock that defers concurrent AI edits until release
- Keep the In-App AI Chat panel open in the right-hand sidebar, where Inspector editing and chat share tabs, or switch it to a floating popover; apply natural-language design edits, generate comparison variants, verify, or compile directly on the shared `DevSession` and unified `Cmd+Z` / `Cmd+Shift+Z` Undo/Redo stack
- Interact with AI-proposed variants side-by-side in Comparison Mode with synced shared state and one-click adoption
- When launched through `scripts/dev-studio.sh`, press `Cmd+R` or `Ctrl+R` to rebuild `refinel-cli` and restart Studio; a failed build keeps the current Studio running and shows a failure notice in Studio

### 3. Run a headless dev server

```sh
nix develop --command cargo run -p refinel-cli -- dev examples/counter.rfl --port 4190
```

### 4. Connect thin live preview runtimes

Run-only SwiftUI live preview host on macOS, or embed `RefinelDevRootView` in a macOS or iOS app:

```sh
cd swift/RefinelDevKit
swift run CounterDevApp --ws-url ws://127.0.0.1:4190/ws
```

Android Jetpack Compose runtime in `android/RefinelDevKit`:

- Open `android/RefinelDevKit` in Android Studio and run `:sample-counter`, or pass `--es ws_url ws://<host-ip>:4190/ws` to `CounterDevActivity`
- Both SwiftUI and Android runtimes are run-only live preview and interaction clients with zero editing UI or HUD overlays, rendering live 60fps `PreviewPatch` updates from GPUI Studio while preserving runtime state
- Editing controls, Inspector panels, and Comparison Mode live in GPUI Studio

### 5. Connect an external AI client via stdio MCP

```sh
nix develop --command cargo run -p refinel-cli -- mcp --server http://127.0.0.1:4190
```

Pass `--file examples/counter.rfl` instead of `--server` to run stdio MCP directly against a file without a separate server.

### 6. Compile to native AOT targets

Supported `--target` values are `swiftui` and `compose`. Abstract `:icon/<name>` references compile to native platform icons on every target with zero bundled font or icon files.

```sh
nix develop --command cargo run -p refinel-cli -- compile examples/counter.rfl --target swiftui --out swift/CounterRelease/Sources/CounterApp
nix develop --command cargo run -p refinel-cli -- compile examples/counter.rfl --target compose --out dist/compose
```

Build the generated zero-dependency SwiftUI package for macOS and iOS Simulator:

```sh
cd swift/CounterRelease
swift build
xcodebuild -scheme CounterRelease -destination 'generic/platform=iOS Simulator' build
```

## HTTP Capabilities

Declare `http/get`, `http/post`, or `http/post-json` to call HTTP from actions. All return `(result HttpResponse HttpError)`; HTTP 4xx and 5xx responses are returned as `ok`, while `err` covers invalid URLs, invalid headers, and transport failures.

```lisp
(capabilities
  (use http/get)
  (use http/post-json))

(action load []
  (match (http/get "https://api.example.com/tasks"
           [(HttpHeader :name "Accept" :value "application/json")])
    (case (ok response)
      (set! body (. response body)))
    (case (err error)
      (set! body "failed"))))

(action create []
  (match (http/post-json "https://api.example.com/tasks"
           "{\"title\":\"Review layout\"}"
           [(HttpHeader :name "Authorization" :value "Bearer token")])
    (case (ok response)
      (set! status (. response status)))
    (case (err error)
      (set! body "failed"))))
```

`HttpResponse` has `status`, `headers`, and `body`. Headers are a list of `HttpHeader` records with `name` and `value`. `HttpError` has `InvalidUrl` and `RequestFailed` variants.

`http/get` takes a URL and optional request headers. `http/post` takes a URL, a body, and optional request headers, and sends the body as `text/plain; charset=utf-8`. `http/post-json` takes a URL, a JSON string, and optional request headers, and sends the body as `application/json`. A `Content-Type` entry in the request headers overrides the default. The JSON string is not validated or encoded by the capability.

HTTP capabilities are available on both `swiftui` and `compose`. Android apps need the `android.permission.INTERNET` permission in their manifest. Live preview sends HTTP from the dev server rather than from connected runtimes.

## Screen Lifecycle Hooks

Declare `(on-appear (call <action> ...))`, `(on-disappear (call <action> ...))`, and `(on-change <expr> (call <action> ...))` inside a `(screen ...)` to run actions when the screen opens, stops being visible, or when a watched value changes.

```lisp
(screen Home
  (state query :string "")
  (state body :string "Loading...")

  (action load []
    (match (http/get "https://api.example.com/tasks")
      (case (ok response) (set! body (. response body)))
      (case (err error) (set! body "Failed"))))

  (action search []
    (match (http/get (str "https://api.example.com/tasks?q=" query))
      (case (ok response) (set! body (. response body)))
      (case (err error) (set! body "Failed"))))

  (action cleanup []
    (set! body ""))

  (on-appear (call load))
  (on-change query (call search))
  (on-disappear (call cleanup))
  (view ...))
```

`on-appear` runs when the initial screen opens, when navigating to or replacing with the screen, and when returning to it via `(back)`. `on-disappear` runs when leaving the screen via `(navigate ...)`, `(replace ...)`, or `(back)`, or when unmounting. `on-change` watches any non-unit expression and runs its action whenever the evaluated value changes without firing on initial mount; input nodes (`text-field`, `text-area`, `password-field`, `toggle`, `checkbox`, `slider`, `select`, `date-picker`) also accept `:on-change (call <action> ...)` directly. Hooks can call screen-local or app-level shared actions (including async HTTP actions) and pass screen parameters or state expressions as arguments. Both `swiftui` (`.onAppear` / `.onChange` / `.onDisappear`) and `compose` (`LaunchedEffect` / `DisposableEffect`) compile lifecycle hooks directly to native platform APIs.

## Percentage Sizing

Use a percentage value from `0%` to `100%` on `:width` or `:height` to size an element relative to its parent's content area on that axis. Plain numbers remain absolute points, and `:fill` still fills the parent on that axis.

```lisp
(vstack :id "root"
  (box :id "card" :width 50% :height 25%))
```

Studio's Inspector switches size units between points and percentages and shows a percentage slider and input. Named styles can also define percentage `:width` and `:height`. Percentages are valid only for `:width` and `:height`; other numeric properties reject them.

## Animations

Animated nodes on `swiftui` and `compose` share the same timeline model. Use a built-in preset (`:fade-in`, `:slide-up`, `:slide-down`, `:slide-left`, `:slide-right`, `:pulse`, `:float`, `:bounce`, or `:shake`) with `:duration`, `:delay`, `:loop` (`:once`, `:infinite`, or `:alternate`), and `:easing` (`:linear`, `:ease-in`, `:ease-out`, `:ease-in-out`, or `:spring`).

For custom motion, use `:animate :custom` with up to eight keyframes and an optional cubic-bezier curve:

```lisp
(box :id "card"
  :animate :custom
  :duration 1200
  :delay 100
  :easing "0.33 1 0.68 1"
  :loop :alternate
  :keyframes "0% opacity=0 x=0 y=24; 55% opacity=100 x=0 y=-6; 100% opacity=100 x=0 y=0")
```

Keyframe times are percentages (`0%` to `100%`), opacity is `0`–`100`, and `x`/`y` are pixel offsets. Easing applies between each pair of keyframes. Studio's 動き tab converts the selected preset into editable keyframes when choosing カスタム, previews changes live, and exposes replay and pause controls; the same evaluation is used by the SwiftUI and Android live runtime previews and both compiled targets.

Actions can replay the `:animate` timeline of any animated node with `(animate "<node-id>")`. The statement replays all currently rendered instances of that node, including items inside `for` loops, after state updates are applied. This works in live preview on Studio and connected runtimes and in both compiled targets:

```lisp
(action press []
  (do
    (set! count (+ count 1))
    (animate "card")))
```

The target node must define `:animate`; referencing an unknown node or a node without an animation fails verification.

Declarative triggers replay an animated node from a button press or text-field submission. Put `:animate-on` on the animated node with `:tap/<button-id>` or `:submit/<text-field-id>` matching the source control's `:id`. A triggered animation stays at its final resting frame on appearance and replays each time the event fires; the source control can still have its own `:on-tap` or `:on-submit` action. Studio's 動き tab exposes them under トリガー with a separate event selector and a searchable target dropdown that selects the target control's node ID.

```lisp
(box :id "card"
  :animate :pulse
  :animate-on :tap/press_btn)

(button :id "press_btn" :label "Press")
```

## Components

Define reusable, stateless components at the top level of the app with `(component <Name> [<param> <Type> ...] (view <node>))`. Names start with an uppercase letter. A parameter type is a value type such as `:string`, `:int`, `(list :string)`, or a record, or one of `:color`, `:space`, `:radius`, and `:action`. Put one `(slot)` in the body to receive child nodes from the call site.

```lisp
(component Card [title :string accent :color on-open :action]
  (view
    (vstack :id "root" :gap :space/sm :padding :space/md :bg :color/surface
      (text :id "title" :value title :color accent)
      (slot)
      (button :id "open" :label "Open" :on-tap (call on-open)))))

(Card :id "profile" :title "Ryosei" :accent :color/primary :on-open (call open)
  (text :id "bio" :value (str count)))
```

Every instance needs an `:id` and all arguments. Besides its parameters, an instance accepts any built-in property of the component's root node, such as `:width`, `:bg`, `:padding`, or `:on-tap`. These apply to that instance only and replace the same property in the definition, so a base component can be reused with small differences:

```lisp
(component Button [label :string on-press :action]
  (view
    (button :id "root" :label label :bg :color/primary :color :color/on-accent :radius :radius/md
            :on-tap (call on-press))))

(Button :id "save" :label "Save" :on-press (call save) :width 200)
(Button :id "delete" :label "Delete" :on-press (call delete) :bg :color/danger)
```

When a parameter and a property share a name, the parameter wins. Value parameters can be used anywhere an expression is allowed. `:color`, `:space`, and `:radius` parameters accept a token or a literal and can only be used directly as a property value. A callback is called as `(call <param>)` without arguments; the call site supplies the action and its arguments. Component bodies only see their own parameters, so screen state and actions must be passed in.

Instances are expanded while parsing, so the runtime, Studio, and both compiled targets render plain nodes. Nodes inside an instance get the id `<instance-id>/<inner-id>`, the body's root node takes the instance id, and `:animate-on` references inside the body follow the same naming. In Studio, editing a property of an instance's root node writes it to the call site, so the change stays with that instance, and resetting it brings back the definition's value. On nodes inside an instance, editing a property that came from an argument updates the call site, while other properties update the component definition. The structure inside an instance is edited in the definition.

### Imported component files

Components can also live in separate `.rfl` files and be imported into the app with `(import "components/card.rfl")`. Import paths are relative to the importing file and stay inside the project root, and component files may import other component files. A file component can use the `(params ...)` section with typed parameters and optional defaults:

```lisp
(component Card
  (params
    (title :string)
    (accent :color :color/primary)
    (action_label :string "Open")
    (on-open :action))
  (view
    (vstack :id "root" :gap :space/sm :padding :space/md :bg :color/surface
      (text :id "title" :value title :color accent)
      (slot)
      (button :id "open" :label action_label :on-tap (call on-open)))))
```

Supported parameter types are value types such as `:string`, `:int`, `:float`, `:bool`, and record names, plus `:color`, `:space`, `:radius`, and `:action`. The same component can be used from inline definitions or imported files. `refinel verify`, `refinel compile`, Studio live preview, MCP tools, and AI chat all resolve imports the same way. Component file diagnostics report the component file path and local line numbers, and editing an imported component file on disk hot-reloads the preview. `scripts/dev-studio.sh` and the UI test helper work with imported files; the normal dev server and Studio watch all imported component files. Editing a property of an element inside an imported component instance updates the call-site argument when the property came from an argument, or the component definition file otherwise, and unified Undo/Redo restores both files.

## MCP Tools

AI editing tools read and write a structured JSON document instead of raw `.rfl` source. The server validates every edit and renders canonical S-expressions for only the changed nodes or declarations, so brackets, escaping, and indentation are never authored by the model. Edit tools return only `ok`, `revision`, `changed`, and `changed_nodes`; `apply_edits` batches multiple edits atomically. The MCP surface advertises eleven core tools:

| Tool | Purpose |
| --- | --- |
| `get_document` | Read the app document with path, revision, active screen, runtime `state`, and `selected_node_id` when selected; optional `screen` or `node_id` scopes the result, and `summary: true` returns a compact structural outline |
| `get_language_reference` | Read compiler-generated Refinel DSL reference by topic (`views`, `props`, `animation`, `ticks`, `expressions`, `statements`, `types`, `functions`, `capabilities`) |
| `update_node` | Edit one node in a call: set multiple properties with `props` (`null` removes), single `prop`/`value`/`token_ref`/`icon_ref`/`remove`, `toggle_stack_axis`, `move_node`, or low-level `ops`; `token_ref` without `node_id` updates a token definition |
| `apply_edits` | Apply 1–50 document edits atomically in order, using flat `{"op": ..., ...fields}` edits or legacy `{"tool": ..., "arguments": ...}` edits; supports node/screen/capability edits plus unified `upsert`, `rename` (with automatic reference updates), and `remove` across targets |
| `propose_variants` | Propose verified structured screen variants for live side-by-side comparison with shared state sync |
| `list_components` | List imported component files, components, parameters, and defaults |
| `get_component` | Read one imported component definition with its structured view and parameters |
| `upsert_component` | Create or replace a component in a separate `.rfl` file, validate the project, and import the file into the app |
| `remove_component` | Remove a component and delete its file and app import when the file becomes empty |
| `verify` | Run syntax, unique node ID, abstract icon, token, capability, optional target capability compatibility, and type checks |
| `compile` | Emit zero-dependency source files for `swiftui` or `compose` with no dev runtime or interpreter dependency |

Legacy individual tool names (`get_source`, `get_selection`, `get_state`, `insert_node`, `replace_node`, `remove_node`, `replace_screen`, `remove_screen`, `set_capabilities`, `upsert_token`/`remove_token`, `upsert_style`/`remove_style`, `upsert_record`/`remove_record`, `upsert_enum`/`remove_enum`, `upsert_function`/`remove_function`, `upsert_state`/`remove_state`, `upsert_action`/`remove_action`, `upsert_tick`/`remove_tick`, `rename_app`) remain accepted through `tools/call` and the CLI tool protocol for backwards compatibility, and legacy `sexpr` fields on `replace_screen` and `propose_variants` still work for older MCP clients.

Component edits through `upsert_component` and `remove_component` update the component file and app import together, validate the whole project before writing, and participate in unified Undo/Redo including persisted history across restarts. The built-in AI chat advertises the same component tools and guidance, so it can split reusable UI into a component file and place instances on a screen.

## Verification Commands

```sh
nix develop --command cargo clippy --workspace --all-targets -- -D warnings
nix develop --command cargo build --workspace
nix develop --command cargo test --workspace
cd swift/RefinelDevKit && swift build -Xswiftc -warnings-as-errors && swift test -Xswiftc -warnings-as-errors
cd swift/RefinelDevKit && xcodebuild -scheme RefinelDevKit -destination 'generic/platform=iOS Simulator' build OTHER_SWIFT_FLAGS="-warnings-as-errors"
cd swift/CounterRelease && swift build -Xswiftc -warnings-as-errors
cd swift/CounterRelease && xcodebuild -scheme CounterRelease -destination 'generic/platform=iOS Simulator' build OTHER_SWIFT_FLAGS="-warnings-as-errors"
```
