use refinel_codegen::compile_swiftui;
use refinel_core::ast::{App, Expr, LiteralValue, PropValue, ValueType, ViewKind, ViewNode};
use refinel_parity::{LayoutApp, TraceApp, TraceStep};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SWIFT_HARNESS_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn unique_tmp_dir(prefix: &str) -> PathBuf {
    let id = SWIFT_HARNESS_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}_{}_{id}", std::process::id()))
}

fn is_swift_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "associatedtype"
            | "class"
            | "deinit"
            | "enum"
            | "extension"
            | "fileprivate"
            | "func"
            | "import"
            | "init"
            | "inout"
            | "internal"
            | "let"
            | "open"
            | "operator"
            | "private"
            | "protocol"
            | "public"
            | "rethrows"
            | "static"
            | "struct"
            | "subscript"
            | "typealias"
            | "var"
            | "break"
            | "case"
            | "catch"
            | "continue"
            | "default"
            | "defer"
            | "do"
            | "else"
            | "fallthrough"
            | "for"
            | "guard"
            | "if"
            | "in"
            | "repeat"
            | "return"
            | "switch"
            | "where"
            | "while"
            | "as"
            | "Any"
            | "false"
            | "is"
            | "nil"
            | "super"
            | "self"
            | "Self"
            | "throw"
            | "throws"
            | "true"
            | "try"
    )
}

pub(crate) fn swift_ident(raw: &str) -> String {
    let mut out = String::new();
    let mut first_part = true;
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            if first_part {
                out.push(first.to_ascii_lowercase());
                first_part = false;
            } else {
                out.push(first.to_ascii_uppercase());
            }
            out.extend(chars);
        }
    }
    if out.is_empty() {
        return "_unnamed".to_string();
    }
    if out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    if is_swift_keyword(&out) {
        format!("`{out}`")
    } else {
        out
    }
}

pub(crate) fn pascal_case(raw: &str) -> String {
    let mut out = String::new();
    for part in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

pub(crate) fn swift_string_lit(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn swift_format(prefix: &str, ty: &ValueType, expr: &str) -> String {
    match ty {
        ValueType::Int => format!("{prefix}RefinelRuntime.intToText({expr})"),
        ValueType::Float => format!("{prefix}RefinelRuntime.floatToText({expr})"),
        ValueType::Bool => format!("{prefix}RefinelRuntime.boolToText({expr})"),
        ValueType::String => expr.to_string(),
        ValueType::List(inner) => {
            let item = swift_format(prefix, inner, "$0");
            format!("(\"[\" + ({expr}).map {{ {item} }}.joined(separator: \", \") + \"]\")")
        }
        ValueType::Option(inner) => {
            let item = swift_format(prefix, inner, "$0");
            format!("(({expr}).map {{ \"some(\" + {item} + \")\" }} ?? \"none\")")
        }
        ValueType::Unit => "\"\"".to_string(),
        _ => format!("String(describing: {expr})"),
    }
}

pub(crate) fn swift_text_expr(app: &App, prefix: &str, prop: &PropValue) -> Option<String> {
    match prop {
        PropValue::Literal(LiteralValue::Str(s)) => Some(swift_string_lit(s)),
        PropValue::Literal(LiteralValue::Int(i)) => Some(swift_string_lit(&i.to_string())),
        PropValue::Literal(LiteralValue::Float(f)) => {
            Some(swift_string_lit(&refinel_core::sexpr::format_number(*f)))
        }
        PropValue::Literal(LiteralValue::Bool(b)) => {
            Some(swift_string_lit(if *b { "true" } else { "false" }))
        }
        PropValue::Expr { expr, .. } => swift_expr_text(app, prefix, expr),
        _ => None,
    }
}

pub(crate) fn swift_expr_text(app: &App, prefix: &str, expr: &Expr) -> Option<String> {
    match expr {
        Expr::Str(s, _) => Some(swift_string_lit(s)),
        Expr::Int(i, _) => Some(swift_string_lit(&i.to_string())),
        Expr::Bool(b, _) => Some(swift_string_lit(if *b { "true" } else { "false" })),
        Expr::Var(name, _) => {
            if let Some(st) = app.states.iter().find(|s| s.name == *name) {
                let field = format!("store.{}", swift_ident(name));
                Some(swift_format(prefix, &st.ty, &field))
            } else if let Some(d) = app.derived.iter().find(|d| d.name == *name) {
                let field = format!("store.{}", swift_ident(name));
                Some(swift_format(prefix, &d.ty, &field))
            } else {
                None
            }
        }
        Expr::StrConcat { args, .. } => {
            let mut pieces = Vec::new();
            for arg in args {
                pieces.push(swift_expr_text(app, prefix, arg)?);
            }
            if pieces.is_empty() {
                Some("\"\"".to_string())
            } else {
                Some(format!("({})", pieces.join(" + ")))
            }
        }
        _ => None,
    }
}

pub(crate) fn collect_text_nodes<'a>(node: &'a ViewNode, out: &mut Vec<&'a ViewNode>) {
    if node.kind == ViewKind::Text {
        out.push(node);
    }
    for child in &node.children {
        collect_text_nodes(child, out);
    }
}

pub(crate) struct TextBinding {
    pub(crate) node_id: String,
    pub(crate) expr: String,
}

pub(crate) fn swift_text_bindings(app: &App, prefix: &str) -> Vec<TextBinding> {
    let mut out = Vec::new();
    for screen in &app.screens {
        let mut nodes = Vec::new();
        collect_text_nodes(&screen.view, &mut nodes);
        for node in nodes {
            let Some(id) = node.id.clone() else { continue };
            let Some(prop) = node.prop("value") else {
                continue;
            };
            let Some(expr) = swift_text_expr(app, prefix, &prop.value) else {
                continue;
            };
            out.push(TextBinding { node_id: id, expr });
        }
    }
    out
}

pub(crate) fn swift_active_screen_fn(app: &App, idx: usize) -> String {
    let prefix = format!("P{idx}");
    let store_ty = format!("{prefix}RefinelAppStore");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "@MainActor\nprivate func __activeScreen{idx}(_ store: {store_ty}) -> String {{"
    );
    out.push_str("    guard let entry = store.routeStack.last else { return \"\" }\n");
    out.push_str("    switch entry.route {\n");
    for screen in &app.screens {
        let case = swift_ident(&screen.name);
        let _ = writeln!(
            out,
            "    case .{case}: return {}",
            swift_string_lit(&screen.name)
        );
    }
    out.push_str("    }\n}\n");
    out
}

pub(crate) fn swift_state_fn(app: &App, idx: usize) -> String {
    let prefix = format!("P{idx}");
    let store_ty = format!("{prefix}RefinelAppStore");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "@MainActor\nprivate func __state{idx}(_ store: {store_ty}) -> [String: String] {{"
    );
    if app.states.is_empty() && app.derived.is_empty() {
        out.push_str("    _ = store\n    return [:]\n}\n");
        return out;
    }
    out.push_str("    var out: [String: String] = [:]\n");
    for st in &app.states {
        let expr = swift_format(&prefix, &st.ty, &format!("store.{}", swift_ident(&st.name)));
        let _ = writeln!(out, "    out[{}] = {expr}", swift_string_lit(&st.name));
    }
    for d in &app.derived {
        let expr = swift_format(&prefix, &d.ty, &format!("store.{}", swift_ident(&d.name)));
        let _ = writeln!(out, "    out[{}] = {expr}", swift_string_lit(&d.name));
    }
    out.push_str("    return out\n}\n");
    out
}

pub(crate) fn swift_async_log_fn(app: &App, idx: usize) -> String {
    let prefix = format!("P{idx}");
    let store_ty = format!("{prefix}RefinelAppStore");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "@MainActor\nprivate func __asyncLog{idx}(_ store: {store_ty}) -> [String] {{"
    );
    let has_log = app
        .states
        .iter()
        .any(|s| s.name == "async_log" && matches!(s.ty, ValueType::String));
    if has_log {
        let _ = writeln!(out, "    let raw = store.{}", swift_ident("async_log"));
        out.push_str("    if raw.isEmpty { return [] }\n");
        out.push_str("    return raw.split(separator: \";\").map(String.init)\n");
    } else {
        out.push_str("    _ = store\n    return []\n");
    }
    out.push_str("}\n");
    out
}

fn swift_snapshot_fn(app: &App, idx: usize, bindings: &[TextBinding]) -> String {
    let prefix = format!("P{idx}");
    let store_ty = format!("{prefix}RefinelAppStore");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "@MainActor\nprivate func __snapshot{idx}(step: Int, win: NSWindow, store: {store_ty}) -> [String: Any] {{"
    );
    out.push_str("    let ids = __visibleNodeIds(win: win)\n");
    out.push_str("    let idSet = Set(ids)\n");
    out.push_str("    var texts: [String: String] = [:]\n");
    for b in bindings {
        let _ = writeln!(
            out,
            "    if idSet.contains({}) {{ texts[{}] = {} }}",
            swift_string_lit(&b.node_id),
            swift_string_lit(&b.node_id),
            b.expr
        );
    }
    let _ = writeln!(
        out,
        "    return [\"step\": step, \"active_screen\": __activeScreen{idx}(store), \"can_go_back\": store.canGoBack, \"state\": __state{idx}(store), \"visible_ids\": ids, \"texts\": texts, \"async_log\": __asyncLog{idx}(store)]"
    );
    out.push_str("}\n");
    let _ = app;
    out
}

const SWIFT_PRELUDE: &str = r##"import AppKit
import SwiftUI
import Foundation

private func __realSwiftId<V: View, ID: Hashable>(_ view: V, _ value: ID) -> some View {
    view.id(value)
}

@MainActor
private enum __ParityProbeRegistry {
    static let all = NSHashTable<__ParityProbeNSView>.weakObjects()
}

@MainActor
private final class __ParityProbeNSView: NSView {
    var nodeId: String
    init(nodeId: String) {
        self.nodeId = nodeId
        super.init(frame: .zero)
        __ParityProbeRegistry.all.add(self)
    }
    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

private struct __ParityIdProbe: NSViewRepresentable {
    let nodeId: String
    func makeNSView(context: Context) -> __ParityProbeNSView {
        __ParityProbeNSView(nodeId: nodeId)
    }
    func updateNSView(_ nsView: __ParityProbeNSView, context: Context) {
        nsView.nodeId = nodeId
    }
}

extension View {
    public func id(_ nodeId: String) -> some View {
        __realSwiftId(
            self
                .accessibilityIdentifier(nodeId)
                .background(
                    __ParityIdProbe(nodeId: nodeId)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                ),
            nodeId
        )
    }
}

private final class __ParityHeadlessWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

@MainActor
private func __parityFail(_ message: String) -> Never {
    let data = ("PARITY_FAIL: " + message + "\n").data(using: .utf8)!
    FileHandle.standardError.write(data)
    exit(1)
}

@MainActor
private func __pump(_ ticks: Int = 6, step: TimeInterval = 0.01) {
    for _ in 0..<ticks {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: step))
        for w in NSApplication.shared.windows {
            w.contentView?.layoutSubtreeIfNeeded()
            for sh in w.sheets {
                sh.contentView?.layoutSubtreeIfNeeded()
            }
        }
    }
}

@MainActor
private func __effectiveAlpha(_ view: NSView) -> CGFloat {
    var cur: NSView? = view
    var a: CGFloat = 1.0
    while let v = cur {
        a *= v.alphaValue
        cur = v.superview
    }
    return a
}

@MainActor
private func __liveProbes(mainWin: NSWindow, id: String) -> [__ParityProbeNSView] {
    var windows: [NSWindow] = [mainWin]
    windows.append(contentsOf: mainWin.sheets)
    var out: [__ParityProbeNSView] = []
    for obj in __ParityProbeRegistry.all.allObjects {
        guard obj.nodeId == id || obj.nodeId.hasPrefix(id + "#") else { continue }
        guard let w = obj.window, windows.contains(where: { $0 === w }) else { continue }
        if obj.isHiddenOrHasHiddenAncestor { continue }
        if __effectiveAlpha(obj) <= 0.001 { continue }
        out.append(obj)
    }
    return out
}

@MainActor
private func __visibleNodeIds(win: NSWindow) -> [String] {
    var windows: [NSWindow] = [win]
    windows.append(contentsOf: win.sheets)
    var ids = Set<String>()
    for obj in __ParityProbeRegistry.all.allObjects {
        guard let w = obj.window, windows.contains(where: { $0 === w }) else { continue }
        if obj.isHiddenOrHasHiddenAncestor { continue }
        if __effectiveAlpha(obj) <= 0.001 { continue }
        ids.insert(obj.nodeId)
    }
    return ids.sorted()
}

@MainActor
private func __visibleRects(win: NSWindow) -> [String: [String: Double]] {
    guard let content = win.contentView else { return [:] }
    let vh = Double(content.bounds.height)
    var out: [String: [String: Double]] = [:]
    for obj in __ParityProbeRegistry.all.allObjects {
        guard let w = obj.window, w === win else { continue }
        if obj.isHiddenOrHasHiddenAncestor { continue }
        if __effectiveAlpha(obj) <= 0.001 { continue }
        let rect = obj.convert(obj.bounds, to: nil)
        out[obj.nodeId] = [
            "x": Double(rect.minX),
            "y": vh - Double(rect.maxY),
            "width": Double(rect.width),
            "height": Double(rect.height),
        ]
    }
    return out
}

@MainActor
private func __collectViews<T: NSView>(in root: NSView, of type: T.Type, into out: inout [T]) {
    if let match = root as? T {
        out.append(match)
    }
    for sub in root.subviews {
        __collectViews(in: sub, of: type, into: &out)
    }
}

@MainActor
private func __findIntersecting<T: NSView>(in win: NSWindow, rect: NSRect, of type: T.Type, where pred: (T) -> Bool = { _ in true }) -> [T] {
    guard let root = win.contentView else { return [] }
    var all: [T] = []
    __collectViews(in: root, of: type, into: &all)
    return all.filter { v in
        if v.isHiddenOrHasHiddenAncestor { return false }
        let vr = v.convert(v.bounds, to: nil)
        return vr.intersects(rect.insetBy(dx: -2, dy: -2)) && pred(v)
    }
}

@MainActor
private func __sendClick(win: NSWindow, at point: NSPoint) {
    let ts = ProcessInfo.processInfo.systemUptime
    if let down = NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [], timestamp: ts, windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1.0),
       let up = NSEvent.mouseEvent(with: .leftMouseUp, location: point, modifierFlags: [], timestamp: ts + 0.01, windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0.0) {
        win.sendEvent(down)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        win.sendEvent(up)
    }
}

@MainActor
private func __tap(win: NSWindow, id: String) {
    __pump(4)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {
        __parityFail("Tap('\(id)'): live node not found")
    }
    let rect = p.convert(p.bounds, to: nil)
    let btns = __findIntersecting(in: w, rect: rect, of: NSButton.self)
    if let btn = btns.first {
        if btn.isEnabled {
            btn.performClick(nil)
        }
    } else {
        __sendClick(win: w, at: NSPoint(x: rect.midX, y: rect.midY))
    }
    __pump(6)
}

@MainActor
private func __toggle(win: NSWindow, id: String) {
    __pump(4)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {
        __parityFail("ToggleControl('\(id)'): live node not found")
    }
    let rect = p.convert(p.bounds, to: nil)
    let switches = __findIntersecting(in: w, rect: rect, of: NSSwitch.self)
    if let sw = switches.first {
        if sw.isEnabled {
            sw.performClick(nil)
        }
        __pump(6)
        return
    }
    let btns = __findIntersecting(in: w, rect: rect, of: NSButton.self)
    if let btn = btns.first {
        if btn.isEnabled {
            btn.performClick(nil)
        }
        __pump(6)
        return
    }
    __sendClick(win: w, at: NSPoint(x: rect.minX + 6.0, y: rect.midY))
    __pump(6)
}

@MainActor
private func __inputText(win: NSWindow, id: String, value: String) {
    __pump(4)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {
        __parityFail("InputText('\(id)'): live node not found")
    }
    let rect = p.convert(p.bounds, to: nil)
    let fields = __findIntersecting(in: w, rect: rect, of: NSTextField.self) { $0.isEditable }
    if let tf = fields.first {
        if tf.isEnabled && tf.isEditable {
            w.makeFirstResponder(tf)
            if let ed = tf.currentEditor() as? NSTextView {
                ed.string = value
                ed.didChangeText()
            } else {
                tf.stringValue = value
                NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: tf)
            }
        }
        __pump(6)
        return
    }
    let tvs = __findIntersecting(in: w, rect: rect, of: NSTextView.self)
    if let tv = tvs.first {
        let hit = w.contentView?.hitTest(NSPoint(x: rect.midX, y: rect.midY))
        let inside = hit.map { $0 === tv || $0.isDescendant(of: tv) } ?? false
        if tv.isEditable && inside {
            w.makeFirstResponder(tv)
            tv.string = value
            tv.didChangeText()
        }
        __pump(6)
        return
    }
    __parityFail("InputText('\(id)'): no editable field found")
}

@MainActor
private func __advanceTime(win: NSWindow, ms: UInt64) {
    let end = Date(timeIntervalSinceNow: Double(ms) / 1000.0)
    while Date() < end {
        let next = min(end, Date(timeIntervalSinceNow: 0.01))
        RunLoop.main.run(until: next)
        win.contentView?.layoutSubtreeIfNeeded()
    }
    __pump(2)
}
"##;

pub(crate) fn patch_swift_storage_get(src: &str) -> String {
    let marker = "    public static func get(_ key: String) async -> Optional<String> {\n";
    let Some(start) = src.find(marker) else {
        return src.to_string();
    };
    let body_start = start + marker.len();
    let Some(rel_end) = src[body_start..].find("\n    }\n") else {
        return src.to_string();
    };
    let end = body_start + rel_end + "\n    }\n".len();
    let replacement = "    public static func get(_ key: String) async -> Optional<String> {\n        try? await Task.sleep(nanoseconds: 20_000_000)\n        return \"value-from-capability\"\n    }\n";
    let mut out = String::with_capacity(src.len() + replacement.len());
    out.push_str(&src[..start]);
    out.push_str(replacement);
    out.push_str(&src[end..]);
    out
}

fn swiftc_config() -> Option<(String, Option<PathBuf>, PathBuf)> {
    if !Path::new("/usr/bin/swiftc").exists() {
        return None;
    }
    let sdk_out = Command::new("/usr/bin/xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .ok()?;
    if !sdk_out.status.success() {
        return None;
    }
    let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
    if sdk.is_empty() {
        return None;
    }
    let plugin = Command::new("/usr/bin/xcrun")
        .args(["--find", "swiftc"])
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .and_then(|swiftc| {
            Path::new(&swiftc).ancestors().nth(5).map(|dev| {
                dev.join("Platforms/MacOSX.platform/Developer/usr/lib/swift/host/plugins")
            })
        })
        .filter(|p| p.is_dir());
    let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"),
    };
    let cache = target_dir.join("swiftc-module-cache/parity");
    std::fs::create_dir_all(&cache).ok()?;
    Some((sdk, plugin, cache))
}

pub fn run_swift_parity_batch(cases: &[TraceApp], apps: &[App]) -> Option<Result<String, String>> {
    let (sdk, plugin, module_cache) = swiftc_config()?;
    let tmp_dir = unique_tmp_dir("refinel_parity_swift");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create swift parity temp dir");
    let bin_path = tmp_dir.join("parity_swift_batch");

    let mut harness = String::from(SWIFT_PRELUDE);
    harness.push('\n');
    for (idx, (case, app)) in cases.iter().zip(apps.iter()).enumerate() {
        let prefix = format!("P{idx}");
        let bundle = match compile_swiftui(app) {
            Ok(b) => b,
            Err(e) => {
                return Some(Err(format!(
                    "compile_swiftui failed for {}: {e}",
                    case.name
                )));
            }
        };
        let app_entry = format!("{}.swift", pascal_case(&app.name));
        for (name, body) in &bundle.files {
            let mut body = body.clone();
            if name == &app_entry
                && let Some(pos) = body.find("\n@main")
            {
                body.truncate(pos);
            }
            if app.capabilities.iter().any(|c| c.name == "storage/get") {
                body = patch_swift_storage_get(&body);
            }
            let prefixed = body
                .replace("RefinelAhem", "__REFINEL_AHEM__")
                .replace("Refinel", &format!("{prefix}Refinel"))
                .replace("refinel", &format!("p{idx}refinel"))
                .replace("__REFINEL_AHEM__", "RefinelAhem");
            let file_name = format!("case{idx}_{name}");
            std::fs::write(tmp_dir.join(&file_name), prefixed).expect("write swift parity source");
        }
        let bindings = swift_text_bindings(app, &prefix);
        for text_node in app_text_ids(app) {
            if !bindings.iter().any(|b| b.node_id == text_node) {
                return Some(Err(format!(
                    "parity swift harness cannot evaluate text value for node '{}' in {}",
                    text_node, case.name
                )));
            }
        }
        harness.push_str(&swift_active_screen_fn(app, idx));
        harness.push_str(&swift_state_fn(app, idx));
        harness.push_str(&swift_async_log_fn(app, idx));
        harness.push_str(&swift_snapshot_fn(app, idx, &bindings));
    }

    let mut main_fn = String::new();
    main_fn.push_str("import AppKit\nimport SwiftUI\nimport Foundation\n\n");
    main_fn.push_str(
        "@main\nstruct ParitySwiftHarnessMain {\n    @MainActor\n    static func main() {\n",
    );
    main_fn.push_str(
        "        let app = NSApplication.shared\n        app.setActivationPolicy(.prohibited)\n",
    );
    for (idx, case) in cases.iter().enumerate() {
        let prefix = format!("P{idx}");
        let _ = writeln!(main_fn, "        do {{");
        main_fn.push_str("            let win = __ParityHeadlessWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 900), styleMask: [.borderless], backing: .buffered, defer: false)\n");
        main_fn.push_str("            win.isReleasedWhenClosed = false\n            win.alphaValue = 0\n            win.sharingType = .none\n");
        let _ = writeln!(main_fn, "            let store = {prefix}RefinelAppStore()");
        let _ = writeln!(
            main_fn,
            "            let hosting = NSHostingView(rootView: {prefix}RefinelRootView(store: store))"
        );
        main_fn.push_str("            win.contentView = hosting\n            win.orderBack(nil)\n");
        main_fn.push_str("            __pump(8, step: 0.01)\n");
        main_fn.push_str("            var snaps: [Any] = []\n");
        main_fn.push_str("            var step = 0\n");
        for step in &case.steps {
            match step {
                TraceStep::InspectState => {
                    main_fn.push_str("            __pump(2, step: 0.01)\n");
                }
                TraceStep::Tap { node_id } => {
                    let _ = writeln!(
                        main_fn,
                        "            __tap(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::ToggleControl { node_id } => {
                    let _ = writeln!(
                        main_fn,
                        "            __toggle(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::InputText { node_id, value } => {
                    let _ = writeln!(
                        main_fn,
                        "            __inputText(win: win, id: {}, value: {})",
                        swift_string_lit(node_id),
                        swift_string_lit(value)
                    );
                }
                TraceStep::AdvanceTimeMs { ms } => {
                    let _ = writeln!(main_fn, "            __advanceTime(win: win, ms: {ms})");
                }
            }
            let _ = writeln!(
                main_fn,
                "            snaps.append(__snapshot{idx}(step: step, win: win, store: store))\n            step += 1"
            );
        }
        let _ = writeln!(
            main_fn,
            "            let data = try! JSONSerialization.data(withJSONObject: snaps, options: [.sortedKeys])\n            print(\"@@CASE:{}:\" + String(decoding: data, as: UTF8.self))\n            win.orderOut(nil)\n            win.contentView = nil\n        }}",
            case.name
        );
    }
    main_fn.push_str("    }\n}\n");
    let harness_path = tmp_dir.join("ParityHarnessMain.swift");
    std::fs::write(&harness_path, harness + &main_fn).expect("write swift parity harness");

    let mut swift_paths = Vec::new();
    let entries = std::fs::read_dir(&tmp_dir).expect("read swift parity temp dir");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("swift") {
            swift_paths.push(path);
        }
    }
    swift_paths.sort();

    let mut cmd = Command::new("/usr/bin/swiftc");
    cmd.arg("-Onone")
        .arg("-swift-version")
        .arg("6")
        .arg("-warnings-as-errors")
        .arg("-module-cache-path")
        .arg(&module_cache)
        .arg("-sdk")
        .arg(&sdk)
        .arg("-o")
        .arg(&bin_path);
    if let Some(pp) = &plugin {
        cmd.arg("-plugin-path").arg(pp);
    }
    for p in &swift_paths {
        cmd.arg(p);
    }
    let out = cmd
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .expect("invoke swiftc for parity harness");
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Some(Err(format!("swiftc failed for parity harness:\n{stderr}")));
    }
    let run = Command::new(&bin_path)
        .output()
        .expect("run swift parity harness");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !run.status.success() {
        return Some(Err(format!(
            "swift parity harness failed (status {:?}):\nSTDOUT:\n{}\nSTDERR:\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        )));
    }
    Some(Ok(String::from_utf8_lossy(&run.stdout).into_owned()))
}

pub(crate) fn app_text_ids(app: &App) -> Vec<String> {
    let mut out = Vec::new();
    for screen in &app.screens {
        let mut nodes = Vec::new();
        collect_text_nodes(&screen.view, &mut nodes);
        for node in nodes {
            if let Some(id) = node.id.clone()
                && node.prop("value").is_some()
                && !out.contains(&id)
            {
                out.push(id);
            }
        }
    }
    out
}

fn swift_layout_snapshot_fn(app: &App, idx: usize) -> String {
    let prefix = format!("P{idx}");
    let store_ty = format!("{prefix}RefinelAppStore");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "@MainActor\nprivate func __layoutSnapshot{idx}(step: Int, win: NSWindow, store: {store_ty}) -> [String: Any] {{"
    );
    let _ = writeln!(
        out,
        "    return [\"step\": step, \"state\": __state{idx}(store), \"rects\": __visibleRects(win: win)]"
    );
    out.push_str("}\n");
    let _ = app;
    out
}

pub fn run_swift_layout_batch(
    cases: &[LayoutApp],
    apps: &[App],
    viewport_width: f64,
    viewport_height: f64,
) -> Option<Result<String, String>> {
    let (sdk, plugin, module_cache) = swiftc_config()?;
    let tmp_dir = unique_tmp_dir("refinel_layout_swift");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create swift layout temp dir");
    let bin_path = tmp_dir.join("parity_swift_layout");
    let font_path = tmp_dir.join("RefinelAhem.ttf");
    std::fs::write(&font_path, refinel_parity::ahem_font::ahem_ttf_bytes())
        .expect("write RefinelAhem.ttf");

    let mut harness = String::from(SWIFT_PRELUDE);
    harness.push('\n');
    for (idx, (case, app)) in cases.iter().zip(apps.iter()).enumerate() {
        let prefix = format!("P{idx}");
        let bundle = match compile_swiftui(app) {
            Ok(b) => b,
            Err(e) => {
                return Some(Err(format!(
                    "compile_swiftui failed for {}: {e}",
                    case.name
                )));
            }
        };
        let app_entry = format!("{}.swift", pascal_case(&app.name));
        for (name, body) in &bundle.files {
            let mut body = body.clone();
            if name == &app_entry
                && let Some(pos) = body.find("\n@main")
            {
                body.truncate(pos);
            }
            let prefixed = body
                .replace("RefinelAhem", "__REFINEL_AHEM__")
                .replace("Refinel", &format!("{prefix}Refinel"))
                .replace("refinel", &format!("p{idx}refinel"))
                .replace("__REFINEL_AHEM__", "RefinelAhem");
            let file_name = format!("case{idx}_{name}");
            std::fs::write(tmp_dir.join(&file_name), prefixed).expect("write swift layout source");
        }
        harness.push_str(&swift_active_screen_fn(app, idx));
        harness.push_str(&swift_state_fn(app, idx));
        harness.push_str(&swift_layout_snapshot_fn(app, idx));
    }

    let mut main_fn = String::new();
    main_fn.push_str("import AppKit\nimport SwiftUI\nimport Foundation\nimport CoreText\n\n");
    main_fn.push_str(
        "@main\nstruct ParitySwiftLayoutMain {\n    @MainActor\n    static func main() {\n",
    );
    main_fn.push_str(
        "        let app = NSApplication.shared\n        app.setActivationPolicy(.prohibited)\n",
    );
    let _ = writeln!(
        main_fn,
        "        let __fontUrl = URL(fileURLWithPath: {})",
        swift_string_lit(&font_path.to_string_lossy())
    );
    main_fn
        .push_str("        CTFontManagerRegisterFontsForURL(__fontUrl as CFURL, .process, nil)\n");
    for (idx, case) in cases.iter().enumerate() {
        let prefix = format!("P{idx}");
        let _ = writeln!(main_fn, "        do {{");
        let _ = writeln!(
            main_fn,
            "            let win = __ParityHeadlessWindow(contentRect: NSRect(x: 0, y: 0, width: {viewport_width}, height: {viewport_height}), styleMask: [.borderless], backing: .buffered, defer: false)"
        );
        main_fn.push_str("            win.isReleasedWhenClosed = false\n            win.alphaValue = 0\n            win.sharingType = .none\n");
        let _ = writeln!(main_fn, "            let store = {prefix}RefinelAppStore()");
        let _ = writeln!(
            main_fn,
            "            let hosting = NSHostingView(rootView: {prefix}RefinelRootView(store: store))"
        );
        main_fn.push_str("            win.contentView = hosting\n            win.orderBack(nil)\n");
        main_fn.push_str("            __pump(8, step: 0.01)\n");
        main_fn.push_str("            var snaps: [Any] = []\n");
        main_fn.push_str("            var step = 0\n");
        for step in &case.steps {
            match step {
                TraceStep::InspectState => {
                    main_fn.push_str("            __pump(2, step: 0.01)\n");
                }
                TraceStep::Tap { node_id } => {
                    let _ = writeln!(
                        main_fn,
                        "            __tap(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::ToggleControl { node_id } => {
                    let _ = writeln!(
                        main_fn,
                        "            __toggle(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::InputText { node_id, value } => {
                    let _ = writeln!(
                        main_fn,
                        "            __inputText(win: win, id: {}, value: {})",
                        swift_string_lit(node_id),
                        swift_string_lit(value)
                    );
                }
                TraceStep::AdvanceTimeMs { ms } => {
                    let _ = writeln!(main_fn, "            __advanceTime(win: win, ms: {ms})");
                }
            }
            let _ = writeln!(
                main_fn,
                "            snaps.append(__layoutSnapshot{idx}(step: step, win: win, store: store))\n            step += 1"
            );
        }
        let _ = writeln!(
            main_fn,
            "            let data = try! JSONSerialization.data(withJSONObject: snaps, options: [.sortedKeys])\n            print(\"@@CASE:{}:\" + String(decoding: data, as: UTF8.self))\n            win.orderOut(nil)\n            win.contentView = nil\n        }}",
            case.name
        );
    }
    main_fn.push_str("    }\n}\n");
    let harness_path = tmp_dir.join("ParityLayoutHarnessMain.swift");
    std::fs::write(&harness_path, harness + &main_fn).expect("write swift layout harness");

    let mut swift_paths = Vec::new();
    let entries = std::fs::read_dir(&tmp_dir).expect("read swift layout temp dir");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("swift") {
            swift_paths.push(path);
        }
    }
    swift_paths.sort();

    let mut cmd = Command::new("/usr/bin/swiftc");
    cmd.arg("-Onone")
        .arg("-swift-version")
        .arg("6")
        .arg("-warnings-as-errors")
        .arg("-module-cache-path")
        .arg(&module_cache)
        .arg("-sdk")
        .arg(&sdk)
        .arg("-o")
        .arg(&bin_path);
    if let Some(pp) = &plugin {
        cmd.arg("-plugin-path").arg(pp);
    }
    for p in &swift_paths {
        cmd.arg(p);
    }
    let out = cmd
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .expect("invoke swiftc for layout harness");
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Some(Err(format!("swiftc failed for layout harness:\n{stderr}")));
    }
    let run = Command::new(&bin_path)
        .output()
        .expect("run swift layout harness");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !run.status.success() {
        return Some(Err(format!(
            "swift layout harness failed (status {:?}):\nSTDOUT:\n{}\nSTDERR:\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        )));
    }
    Some(Ok(String::from_utf8_lossy(&run.stdout).into_owned()))
}
