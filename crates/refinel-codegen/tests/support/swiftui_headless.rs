use crate::{acquire_permit, allow_skip_native_tests, swiftc_config};
use refinel_codegen::ContractStep;
use refinel_core::ast::{App, LiteralValue, PropValue, ViewKind, ViewNode};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const RUN_TIMEOUT: Duration = Duration::from_secs(15);

fn fnv1a_hex(parts: &[&[u8]]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for &b in *part {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn pascal_case(raw: &str) -> String {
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
            | "precedencegroup"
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

fn swift_ident(raw: &str) -> String {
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

fn swift_string_lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn screen_view_name(name: &str) -> String {
    let pascal = pascal_case(name);
    if pascal.ends_with("View") {
        pascal
    } else {
        format!("{pascal}View")
    }
}

fn find_ast_node<'a>(node: &'a ViewNode, target: &str) -> Option<&'a ViewNode> {
    if node.id.as_deref() == Some(target) {
        return Some(node);
    }
    for ch in &node.children {
        if let Some(found) = find_ast_node(ch, target) {
            return Some(found);
        }
    }
    None
}

fn collect_alert_ids(node: &ViewNode, out: &mut BTreeSet<String>) {
    if node.kind == ViewKind::Alert
        && let Some(id) = &node.id
    {
        out.insert(id.clone());
    }
    for ch in &node.children {
        collect_alert_ids(ch, out);
    }
}

fn choice_metadata(app: &App, node_id: &str, value: &str) -> (usize, usize, String, bool, bool) {
    let Some(node) = app
        .screens
        .first()
        .and_then(|s| find_ast_node(&s.view, node_id))
    else {
        return (0, 1, value.to_string(), true, false);
    };
    let is_horizontal = match node.kind {
        ViewKind::RadioGroup => node
            .prop("direction")
            .and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Keyword(kw)) => Some(
                    kw.trim()
                        .trim_start_matches(':')
                        .eq_ignore_ascii_case("horizontal"),
                ),
                _ => None,
            })
            .unwrap_or(false),
        _ => true,
    };
    let has_placeholder = node.prop("placeholder").is_some();

    let item_children: Vec<&ViewNode> = node
        .children
        .iter()
        .filter(|ch| matches!(ch.kind, ViewKind::Option | ViewKind::Tab))
        .collect();
    if !item_children.is_empty() {
        let count = item_children.len();
        for (idx, ch) in item_children.iter().enumerate() {
            let val_str = ch
                .prop("value")
                .and_then(|p| match &p.value {
                    PropValue::Literal(LiteralValue::Str(s)) => Some(s.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            if val_str == value {
                let label = ch
                    .prop("label")
                    .and_then(|p| match &p.value {
                        PropValue::Literal(LiteralValue::Str(s)) => Some(s.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| value.to_string());
                return (idx, count, label, is_horizontal, has_placeholder);
            }
        }
        return (0, count, value.to_string(), is_horizontal, has_placeholder);
    }

    if let Some(opts) = node.prop("options").and_then(|p| match &p.value {
        PropValue::Expr {
            expr: refinel_core::ast::Expr::ListLiteral { items, .. },
            ..
        } => Some(items),
        _ => None,
    }) {
        let count = opts.len().max(1);
        for (idx, item) in opts.iter().enumerate() {
            if let refinel_core::ast::Expr::Str(s, _) = item
                && s == value
            {
                return (idx, count, s.clone(), is_horizontal, has_placeholder);
            }
        }
        return (0, count, value.to_string(), is_horizontal, has_placeholder);
    }
    (0, 1, value.to_string(), is_horizontal, has_placeholder)
}

fn slider_bounds(app: &App, node_id: &str) -> (f64, f64) {
    let Some(node) = app
        .screens
        .first()
        .and_then(|s| find_ast_node(&s.view, node_id))
    else {
        return (0.0, 100.0);
    };
    let read_num = |prop: &str, default: f64| {
        node.prop(prop)
            .and_then(|p| match &p.value {
                PropValue::Literal(LiteralValue::Int(i)) => Some(*i as f64),
                PropValue::Literal(LiteralValue::Float(f)) => Some(*f),
                _ => None,
            })
            .unwrap_or(default)
    };
    (read_num("min", 0.0), read_num("max", 100.0))
}

fn generate_harness_main(
    app: &App,
    files: &BTreeMap<String, String>,
    steps: &[ContractStep],
) -> String {
    let first_view = screen_view_name(&app.screens[0].name);
    let has_store = files.contains_key("RefinelAppStore.swift");
    let mut alert_ids = BTreeSet::new();
    for s in &app.screens {
        collect_alert_ids(&s.view, &mut alert_ids);
    }
    let app_state_names: BTreeSet<&str> = app.states.iter().map(|s| s.name.as_str()).collect();

    let mut steps_swift = String::new();
    for (idx, step) in steps.iter().enumerate() {
        let _ = writeln!(steps_swift, "        // Step {idx}: {:?}", step);
        match *step {
            ContractStep::SetBool { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} SetBool({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        store.{} = {}",
                    swift_ident(state),
                    value
                );
                steps_swift.push_str("        __pump(8)\n");
            }
            ContractStep::SetInt { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} SetInt({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        store.{} = {}",
                    swift_ident(state),
                    value
                );
                steps_swift.push_str("        __pump(8)\n");
            }
            ContractStep::SetFloat { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} SetFloat({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        store.{} = {:?}",
                    swift_ident(state),
                    value
                );
                steps_swift.push_str("        __pump(8)\n");
            }
            ContractStep::SetString { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} SetString({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        store.{} = {}",
                    swift_ident(state),
                    swift_string_lit(value)
                );
                steps_swift.push_str("        __pump(8)\n");
            }
            ContractStep::ExpectBool { state, expected } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} ExpectBool({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        __expectEq(step: {idx}, name: {}, actual: store.{}, expected: {expected})",
                    swift_string_lit(state),
                    swift_ident(state)
                );
            }
            ContractStep::ExpectInt { state, expected } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} ExpectInt({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        __expectEq(step: {idx}, name: {}, actual: store.{}, expected: {expected})",
                    swift_string_lit(state),
                    swift_ident(state)
                );
            }
            ContractStep::ExpectFloat {
                state,
                expected,
                tolerance,
            } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} ExpectFloat({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        __expectFloat(step: {idx}, name: {}, actual: Double(store.{}), expected: {expected:?}, tolerance: {tolerance:?})",
                    swift_string_lit(state),
                    swift_ident(state)
                );
            }
            ContractStep::ExpectString { state, expected } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "SwiftUI contract step {idx} ExpectString({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    steps_swift,
                    "        __expectEq(step: {idx}, name: {}, actual: store.{}, expected: {})",
                    swift_string_lit(state),
                    swift_ident(state),
                    swift_string_lit(expected)
                );
            }
            ContractStep::ExpectNodeExists(node_id) => {
                let is_alert = alert_ids.contains(node_id);
                let _ = writeln!(
                    steps_swift,
                    "        __expectNodeExists(step: {idx}, win: win, id: {}, isAlert: {is_alert})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::ExpectNodeAbsent(node_id) => {
                let is_alert = alert_ids.contains(node_id);
                let _ = writeln!(
                    steps_swift,
                    "        __expectNodeAbsent(step: {idx}, win: win, id: {}, isAlert: {is_alert})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::Tap(node_id) => {
                let _ = writeln!(
                    steps_swift,
                    "        __tap(step: {idx}, win: win, id: {})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::ToggleControl(node_id) => {
                let _ = writeln!(
                    steps_swift,
                    "        __toggle(step: {idx}, win: win, id: {})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::InputText { node_id, value } => {
                let _ = writeln!(
                    steps_swift,
                    "        __inputText(step: {idx}, win: win, id: {}, value: {})",
                    swift_string_lit(node_id),
                    swift_string_lit(value)
                );
            }
            ContractStep::Submit(node_id) => {
                let _ = writeln!(
                    steps_swift,
                    "        __submit(step: {idx}, win: win, id: {})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::AdjustSlider { node_id, value } => {
                let (min_v, max_v) = slider_bounds(app, node_id);
                let _ = writeln!(
                    steps_swift,
                    "        __adjustSlider(step: {idx}, win: win, id: {}, value: {value:?}, minVal: {min_v:?}, maxVal: {max_v:?})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::StepBy { node_id, delta } => {
                let _ = writeln!(
                    steps_swift,
                    "        __stepBy(step: {idx}, win: win, id: {}, delta: {delta})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::SelectChoice { node_id, value } => {
                let kind_str = app
                    .screens
                    .first()
                    .and_then(|s| find_ast_node(&s.view, node_id))
                    .map(|n| n.kind.as_str())
                    .unwrap_or("select");
                let (opt_idx, opt_count, display_label, is_horiz, has_ph) =
                    choice_metadata(app, node_id, value);
                let _ = writeln!(
                    steps_swift,
                    "        __selectChoice(step: {idx}, win: win, id: {}, kind: {}, value: {}, label: {}, optIdx: {opt_idx}, optCount: {opt_count}, isHorizontal: {is_horiz}, hasPlaceholder: {has_ph})",
                    swift_string_lit(node_id),
                    swift_string_lit(kind_str),
                    swift_string_lit(value),
                    swift_string_lit(&display_label)
                );
            }
            ContractStep::ConfirmAlert(node_id) => {
                let _ = writeln!(
                    steps_swift,
                    "        __confirmAlert(step: {idx}, win: win, id: {})",
                    swift_string_lit(node_id)
                );
            }
            ContractStep::DismissOverlay(node_id) => {
                let kind_str = app
                    .screens
                    .first()
                    .and_then(|s| find_ast_node(&s.view, node_id))
                    .map(|n| n.kind.as_str())
                    .unwrap_or("dialog");
                let _ = writeln!(
                    steps_swift,
                    "        __dismissOverlay(step: {idx}, win: win, id: {}, kind: {})",
                    swift_string_lit(node_id),
                    swift_string_lit(kind_str)
                );
            }
            ContractStep::ExpectNodePropString {
                node_id,
                prop,
                expected,
            } => {
                let _ = writeln!(
                    steps_swift,
                    "        __expectPropString(step: {idx}, win: win, id: {}, prop: {}, expected: {})",
                    swift_string_lit(node_id),
                    swift_string_lit(prop),
                    swift_string_lit(expected)
                );
            }
            ContractStep::ExpectNodePropBool {
                node_id,
                prop,
                expected,
            } => {
                let _ = writeln!(
                    steps_swift,
                    "        __expectPropBool(step: {idx}, win: win, id: {}, prop: {}, expected: {expected})",
                    swift_string_lit(node_id),
                    swift_string_lit(prop)
                );
            }
        }
    }

    let root_setup = if has_store {
        format!(
            "let store = RefinelAppStore()\n        let hosting = NSHostingView(rootView: {first_view}(store: store))"
        )
    } else {
        format!("let hosting = NSHostingView(rootView: {first_view}())")
    };

    format!(
        r##"import AppKit
import SwiftUI

private func __realSwiftId<V: View, ID: Hashable>(_ view: V, _ value: ID) -> some View {{
    view.id(value)
}}

@MainActor
private enum __RefinelProbeRegistry {{
    static let all = NSHashTable<__ProbeNSView>.weakObjects()
}}

@MainActor
private final class __ProbeNSView: NSView {{
    var nodeId: String
    init(nodeId: String) {{
        self.nodeId = nodeId
        super.init(frame: .zero)
        __RefinelProbeRegistry.all.add(self)
    }}
    @available(*, unavailable)
    required init?(coder: NSCoder) {{ fatalError() }}
    override func hitTest(_ point: NSPoint) -> NSView? {{ nil }}
}}

private struct __RefinelIdProbe: NSViewRepresentable {{
    let nodeId: String
    func makeNSView(context: Context) -> __ProbeNSView {{
        __ProbeNSView(nodeId: nodeId)
    }}
    func updateNSView(_ nsView: __ProbeNSView, context: Context) {{
        nsView.nodeId = nodeId
    }}
}}

extension View {{
    public func id(_ nodeId: String) -> some View {{
        __realSwiftId(
            self
                .accessibilityIdentifier(nodeId)
                .background(
                    __RefinelIdProbe(nodeId: nodeId)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                ),
            nodeId
        )
    }}
}}

private final class __HeadlessWindow: NSWindow {{
    override var canBecomeKey: Bool {{ true }}
    override var canBecomeMain: Bool {{ true }}
}}

@MainActor
private func __fail(_ message: String) -> Never {{
    let data = ("FAIL: " + message + "\n").data(using: .utf8)!
    FileHandle.standardError.write(data)
    exit(1)
}}

@MainActor
private func __pump(_ ticks: Int = 6, step: TimeInterval = 0.015) {{
    for _ in 0..<ticks {{
        RunLoop.main.run(until: Date(timeIntervalSinceNow: step))
        for w in NSApplication.shared.windows {{
            w.contentView?.layoutSubtreeIfNeeded()
            for sh in w.sheets {{
                sh.contentView?.layoutSubtreeIfNeeded()
            }}
        }}
    }}
}}

@MainActor
private func __effectiveAlpha(_ view: NSView) -> CGFloat {{
    var cur: NSView? = view
    var a: CGFloat = 1.0
    while let v = cur {{
        a *= v.alphaValue
        cur = v.superview
    }}
    return a
}}

@MainActor
private func __liveProbes(mainWin: NSWindow, id: String) -> [__ProbeNSView] {{
    var windows: [NSWindow] = [mainWin]
    windows.append(contentsOf: mainWin.sheets)
    var out: [__ProbeNSView] = []
    for obj in __RefinelProbeRegistry.all.allObjects {{
        guard obj.nodeId == id || obj.nodeId.hasPrefix(id + "#") else {{ continue }}
        guard let w = obj.window, windows.contains(where: {{ $0 === w }}) else {{ continue }}
        if obj.isHiddenOrHasHiddenAncestor {{ continue }}
        if __effectiveAlpha(obj) <= 0.001 {{ continue }}
        out.append(obj)
    }}
    return out
}}

@MainActor
private func __collectViews<T: NSView>(in root: NSView, of type: T.Type, into out: inout [T]) {{
    if let match = root as? T {{
        out.append(match)
    }}
    for sub in root.subviews {{
        __collectViews(in: sub, of: type, into: &out)
    }}
}}

@MainActor
private func __findIntersecting<T: NSView>(in win: NSWindow, rect: NSRect, of type: T.Type, where pred: (T) -> Bool = {{ _ in true }}) -> [T] {{
    guard let root = win.contentView else {{ return [] }}
    var all: [T] = []
    __collectViews(in: root, of: type, into: &all)
    let hit = all.filter {{ v in
        if v.isHiddenOrHasHiddenAncestor {{ return false }}
        let vr = v.convert(v.bounds, to: nil)
        return vr.intersects(rect.insetBy(dx: -2, dy: -2)) && pred(v)
    }}
    return hit
}}

@MainActor
private final class __MenuInterceptor: NSObject {{
    static let shared = __MenuInterceptor()
    var targetValue: String? = nil
    var targetLabel: String? = nil
    var fallbackIdx: Int = -1

    func prepare(value: String, label: String, fallbackIdx: Int) {{
        self.targetValue = value
        self.targetLabel = label
        self.fallbackIdx = fallbackIdx
    }}

    func clear() {{
        self.targetValue = nil
        self.targetLabel = nil
        self.fallbackIdx = -1
    }}

    @objc func onBeginTracking(_ note: Notification) {{
        guard targetValue != nil || targetLabel != nil, let m = note.object as? NSMenu else {{ return }}
        m.update()
        m.delegate?.menuNeedsUpdate?(m)
        var matched: Int? = nil
        for (i, item) in m.items.enumerated() {{
            let clean = item.title.trimmingCharacters(in: .whitespacesAndNewlines)
            if item.title == targetLabel || clean == targetLabel || item.title == targetValue || clean == targetValue {{
                matched = i
                break
            }}
        }}
        let pickIdx = matched ?? (fallbackIdx >= 0 && fallbackIdx < m.items.count ? fallbackIdx : -1)
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) {{
            m.cancelTrackingWithoutAnimation()
            if pickIdx >= 0 && pickIdx < m.items.count {{
                let item = m.items[pickIdx]
                if item.isEnabled {{
                    m.performActionForItem(at: pickIdx)
                }}
            }}
        }}
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }}
}}

@MainActor
private func __sendClick(win: NSWindow, at point: NSPoint) {{
    let ts = ProcessInfo.processInfo.systemUptime
    if let down = NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [], timestamp: ts, windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1.0),
       let up = NSEvent.mouseEvent(with: .leftMouseUp, location: point, modifierFlags: [], timestamp: ts + 0.01, windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0.0) {{
        win.sendEvent(down)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        win.sendEvent(up)
    }}
}}

@MainActor
private func __sendDrag(win: NSWindow, from a: NSPoint, to b: NSPoint) {{
    let ts = ProcessInfo.processInfo.systemUptime
    if let down = NSEvent.mouseEvent(with: .leftMouseDown, location: a, modifierFlags: [], timestamp: ts, windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1.0),
       let drag = NSEvent.mouseEvent(with: .leftMouseDragged, location: b, modifierFlags: [], timestamp: ts + 0.02, windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1.0),
       let up = NSEvent.mouseEvent(with: .leftMouseUp, location: b, modifierFlags: [], timestamp: ts + 0.04, windowNumber: win.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 0.0) {{
        win.sendEvent(down)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.015))
        win.sendEvent(drag)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.015))
        win.sendEvent(up)
    }}
}}

@MainActor
private func __escapeEvent(win: NSWindow) -> NSEvent? {{
    let ts = ProcessInfo.processInfo.systemUptime
    return NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ts, windowNumber: win.windowNumber, context: nil, characters: "\u{{1b}}", charactersIgnoringModifiers: "\u{{1b}}", isARepeat: false, keyCode: 53)
}}

@MainActor
private func __expectEq<T: Equatable>(step: Int, name: String, actual: T, expected: T) {{
    if actual != expected {{
        __fail("step \(step) state '\(name)': expected \(expected), got \(actual)")
    }}
}}

@MainActor
private func __expectFloat(step: Int, name: String, actual: Double, expected: Double, tolerance: Double) {{
    if abs(actual - expected) > tolerance {{
        __fail("step \(step) state '\(name)': expected \(expected) +/- \(tolerance), got \(actual)")
    }}
}}

@MainActor
private func __expectNodeExists(step: Int, win: NSWindow, id: String, isAlert: Bool) {{
    __pump(8)
    if isAlert {{
        if win.sheets.isEmpty {{
            __fail("step \(step): expected alert '\(id)' sheet to be presented")
        }}
        return
    }}
    if __liveProbes(mainWin: win, id: id).isEmpty {{
        __fail("step \(step): expected live node '\(id)' to exist")
    }}
}}

@MainActor
private func __expectNodeAbsent(step: Int, win: NSWindow, id: String, isAlert: Bool) {{
    __pump(10)
    if isAlert {{
        if !win.sheets.isEmpty {{
            __fail("step \(step): expected alert '\(id)' sheet to be absent, got \(win.sheets.count) sheet(s)")
        }}
        return
    }}
    let live = __liveProbes(mainWin: win, id: id)
    if !live.isEmpty {{
        __fail("step \(step): expected node '\(id)' to be absent, found \(live.count) live probe(s)")
    }}
}}

@MainActor
private func __tap(step: Int, win: NSWindow, id: String) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) Tap('\(id)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    let btns = __findIntersecting(in: w, rect: rect, of: NSButton.self) {{ !($0 is NSPopUpButton) }}
    if let btn = btns.first {{
        if btn.isEnabled {{
            btn.performClick(nil)
        }}
    }} else {{
        __sendClick(win: w, at: NSPoint(x: rect.midX, y: rect.midY))
    }}
    __pump(8)
}}

@MainActor
private func __toggle(step: Int, win: NSWindow, id: String) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) ToggleControl('\(id)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    let switches = __findIntersecting(in: w, rect: rect, of: NSSwitch.self)
    if let sw = switches.first {{
        if sw.isEnabled {{
            sw.performClick(nil)
        }}
        __pump(10)
        return
    }}
    let btns = __findIntersecting(in: w, rect: rect, of: NSButton.self) {{ !($0 is NSPopUpButton) }}
    if let btn = btns.first {{
        if btn.isEnabled {{
            btn.performClick(nil)
        }}
        __pump(10)
        return
    }}
    __sendClick(win: w, at: NSPoint(x: rect.minX + 6.0, y: max(rect.minY + 4.0, rect.maxY - 12.0)))
    __pump(10)
}}

@MainActor
private func __inputText(step: Int, win: NSWindow, id: String, value: String) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) InputText('\(id)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    let fields = __findIntersecting(in: w, rect: rect, of: NSTextField.self) {{ $0.isEditable }}
    if let tf = fields.first {{
        if tf.isEnabled && tf.isEditable {{
            w.makeFirstResponder(tf)
            if let ed = tf.currentEditor() as? NSTextView {{
                ed.string = value
                ed.didChangeText()
            }} else {{
                tf.stringValue = value
                NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: tf)
            }}
        }}
        __pump(8)
        return
    }}
    let tvs = __findIntersecting(in: w, rect: rect, of: NSTextView.self)
    if let tv = tvs.first {{
        let hit = w.contentView?.hitTest(NSPoint(x: rect.midX, y: rect.midY))
        let hitInsideEditor = hit.map {{ $0 === tv || $0.isDescendant(of: tv) }} ?? false
        if tv.isEditable && hitInsideEditor {{
            w.makeFirstResponder(tv)
            tv.string = value
            tv.didChangeText()
        }}
        __pump(8)
        return
    }}
    __fail("step \(step) InputText('\(id)'): no editable NSTextField/NSTextView found")
}}

@MainActor
private func __submit(step: Int, win: NSWindow, id: String) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) Submit('\(id)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    let fields = __findIntersecting(in: w, rect: rect, of: NSTextField.self)
    guard let tf = fields.first else {{
        __fail("step \(step) Submit('\(id)'): no NSTextField found")
    }}
    if tf.isEnabled && tf.isEditable {{
        w.makeFirstResponder(tf)
        let handled = tf.delegate?.control?(tf, textView: (tf.currentEditor() as? NSTextView) ?? NSTextView(), doCommandBy: #selector(NSResponder.insertNewline(_:))) ?? false
        if !handled {{
            if let act = tf.action {{
                tf.sendAction(act, to: tf.target)
            }}
            let ts = ProcessInfo.processInfo.systemUptime
            if let ev = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ts, windowNumber: w.windowNumber, context: nil, characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36) {{
                w.sendEvent(ev)
            }}
        }}
    }}
    __pump(8)
}}

@MainActor
private func __adjustSlider(step: Int, win: NSWindow, id: String, value: Double, minVal: Double, maxVal: Double) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) AdjustSlider('\(id)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    let sliders = __findIntersecting(in: w, rect: rect, of: NSSlider.self)
    if let sl = sliders.first {{
        if sl.isEnabled {{
            var v = min(max(value, sl.minValue), sl.maxValue)
            if sl.allowsTickMarkValuesOnly && sl.numberOfTickMarks > 0 {{
                v = sl.closestTickMarkValue(toValue: v)
            }}
            sl.doubleValue = v
            if let act = sl.action {{
                sl.sendAction(act, to: sl.target)
            }}
        }}
        __pump(8)
        return
    }}
    let span = max(maxVal - minVal, 0.0001)
    let ratio = min(max((value - minVal) / span, 0.0), 1.0)
    let pad: CGFloat = 8.0
    let trackW = max(rect.width - 2.0 * pad, 1.0)
    let pt = NSPoint(x: rect.minX + pad + trackW * CGFloat(ratio), y: rect.midY)
    __sendDrag(win: w, from: pt, to: pt)
    __pump(8)
}}

@MainActor
private func __stepBy(step: Int, win: NSWindow, id: String, delta: Int) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) StepBy('\(id)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    let steppers = __findIntersecting(in: w, rect: rect, of: NSStepper.self)
    guard let st = steppers.first else {{
        __fail("step \(step) StepBy('\(id)'): no NSStepper found")
    }}
    if st.isEnabled {{
        let dir = delta >= 0 ? 1.0 : -1.0
        for _ in 0..<abs(delta) {{
            let next = min(max(st.doubleValue + dir * st.increment, st.minValue), st.maxValue)
            st.doubleValue = next
            if let act = st.action {{
                st.sendAction(act, to: st.target)
            }}
            __pump(4)
        }}
    }}
    __pump(6)
}}

@MainActor
private func __selectChoice(step: Int, win: NSWindow, id: String, kind: String, value: String, label: String, optIdx: Int, optCount: Int, isHorizontal: Bool, hasPlaceholder: Bool) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) SelectChoice('\(id)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    if kind == "tabs" {{
        let count = max(optCount, 1)
        let slot = rect.width / CGFloat(count)
        let headerY = rect.maxY - min(rect.height * 0.5, 10.0)
        __sendClick(win: w, at: NSPoint(x: rect.minX + slot * (CGFloat(optIdx) + 0.5), y: headerY))
        __pump(8)
        return
    }}
    let pops = __findIntersecting(in: w, rect: rect, of: NSPopUpButton.self)
    if let pop = pops.first {{
        if pop.isEnabled, let menu = pop.menu {{
            menu.update()
            menu.delegate?.menuNeedsUpdate?(menu)
            var matchedIdx: Int? = nil
            for (i, item) in menu.items.enumerated() {{
                if item.title == label || item.title == value {{
                    matchedIdx = i
                    break
                }}
            }}
            let fallbackIdx = hasPlaceholder ? optIdx + 1 : optIdx
            let finalIdx = matchedIdx ?? (fallbackIdx < menu.items.count ? fallbackIdx : -1)
            if finalIdx >= 0 && finalIdx < menu.items.count {{
                let item = menu.items[finalIdx]
                if item.isEnabled {{
                    pop.select(item)
                    menu.performActionForItem(at: finalIdx)
                }}
            }}
        }}
        __pump(8)
        return
    }}
    let segs = __findIntersecting(in: w, rect: rect, of: NSSegmentedControl.self)
    if let seg = segs.first {{
        if seg.isEnabled && optIdx >= 0 && optIdx < seg.segmentCount && seg.isEnabled(forSegment: optIdx) {{
            seg.selectedSegment = optIdx
            if let act = seg.action {{
                seg.sendAction(act, to: seg.target)
            }}
        }}
        __pump(8)
        return
    }}
    let tabViews = __findIntersecting(in: w, rect: rect, of: NSTabView.self)
    if let tv = tabViews.first {{
        if optIdx >= 0 && optIdx < tv.numberOfTabViewItems {{
            tv.selectTabViewItem(at: optIdx)
        }}
        __pump(8)
        return
    }}
    let pickers = __findIntersecting(in: w, rect: rect, of: NSDatePicker.self)
    if let dp = pickers.first {{
        if dp.isEnabled, var d = RefinelDateHelper.parseISO(value) {{
            if let lo = dp.minDate, d < lo {{ d = lo }}
            if let hi = dp.maxDate, d > hi {{ d = hi }}
            dp.dateValue = d
            if let act = dp.action {{
                dp.sendAction(act, to: dp.target)
            }}
        }}
        __pump(8)
        return
    }}
    if kind == "select" {{
        __MenuInterceptor.shared.prepare(value: value, label: label, fallbackIdx: hasPlaceholder ? optIdx + 1 : optIdx)
        __sendClick(win: w, at: NSPoint(x: rect.midX, y: rect.midY))
        __MenuInterceptor.shared.clear()
        __pump(8)
        return
    }}
    let btns = __findIntersecting(in: w, rect: rect, of: NSButton.self) {{ !($0 is NSPopUpButton) }}
    if btns.count >= 2 {{
        let byTitle = btns.first(where: {{ $0.title == label || $0.title == value }})
        let sorted = btns.sorted {{ a, b in
            let ra = a.convert(a.bounds, to: nil)
            let rb = b.convert(b.bounds, to: nil)
            if isHorizontal {{
                return ra.minX < rb.minX
            }} else {{
                return ra.maxY > rb.maxY
            }}
        }}
        let chosen = byTitle ?? (optIdx < sorted.count ? sorted[optIdx] : sorted[0])
        if chosen.isEnabled {{
            chosen.performClick(nil)
        }}
        __pump(8)
        return
    }}
    let count = max(optCount, 1)
    let pt: NSPoint
    if isHorizontal {{
        let wSlot = rect.width / CGFloat(count)
        pt = NSPoint(x: rect.minX + wSlot * (CGFloat(optIdx) + 0.5), y: rect.midY)
    }} else {{
        let hSlot = rect.height / CGFloat(count)
        pt = NSPoint(x: rect.minX + min(10.0, rect.width * 0.5), y: rect.maxY - hSlot * (CGFloat(optIdx) + 0.5))
    }}
    __sendClick(win: w, at: pt)
    __pump(8)
}}

@MainActor
private func __confirmAlert(step: Int, win: NSWindow, id: String) {{
    __pump(8)
    guard let sheet = win.sheets.first, let root = sheet.contentView else {{
        __fail("step \(step) ConfirmAlert('\(id)'): no alert sheet presented")
    }}
    var btns: [NSButton] = []
    __collectViews(in: root, of: NSButton.self, into: &btns)
    let confirm = btns.first(where: {{ $0.keyEquivalent == "\r" }}) ?? btns.first(where: {{ $0.keyEquivalent != "\u{{1b}}" }})
    guard let btn = confirm else {{
        __fail("step \(step) ConfirmAlert('\(id)'): no confirm NSButton found in sheet")
    }}
    if btn.isEnabled {{
        btn.performClick(nil)
    }}
    __pump(12)
}}

@MainActor
private func __dismissOverlay(step: Int, win: NSWindow, id: String, kind: String) {{
    __pump(8)
    if kind == "alert" {{
        guard let sheet = win.sheets.first, let root = sheet.contentView else {{
            __fail("step \(step) DismissOverlay('\(id)'): no alert sheet presented")
        }}
        var btns: [NSButton] = []
        __collectViews(in: root, of: NSButton.self, into: &btns)
        if btns.count >= 2, let cancel = btns.first(where: {{ $0.keyEquivalent == "\u{{1b}}" }}) {{
            if cancel.isEnabled {{
                cancel.performClick(nil)
            }}
        }}
        __pump(12)
        return
    }}
    if kind == "sheet" {{
        guard let sheet = win.sheets.first, let root = sheet.contentView else {{
            __fail("step \(step) DismissOverlay('\(id)'): no sheet presented")
        }}
        var btns: [NSButton] = []
        __collectViews(in: root, of: NSButton.self, into: &btns)
        if let cancel = btns.first(where: {{ $0.keyEquivalent == "\u{{1b}}" }}) {{
            cancel.performClick(nil)
        }} else if let esc = __escapeEvent(win: sheet) {{
            _ = sheet.performKeyEquivalent(with: esc)
        }}
        __pump(12)
        return
    }}
    if let p = __liveProbes(mainWin: win, id: id).first, let w = p.window {{
        let rect = p.convert(p.bounds, to: nil)
        let cancelBtns = __findIntersecting(in: w, rect: rect, of: NSButton.self) {{ $0.keyEquivalent == "\u{{1b}}" }}
        if let cancel = cancelBtns.first {{
            if cancel.isEnabled {{
                cancel.performClick(nil)
            }}
            __pump(12)
            return
        }}
    }}
    if let esc = __escapeEvent(win: win) {{
        let handled = win.performKeyEquivalent(with: esc)
        if !handled, let p = __liveProbes(mainWin: win, id: id).first {{
            let rect = p.convert(p.bounds, to: nil)
            __sendClick(win: win, at: NSPoint(x: rect.minX + 4, y: rect.minY + 4))
        }}
    }}
    __pump(12)
}}

@MainActor
private func __expectPropString(step: Int, win: NSWindow, id: String, prop: String, expected: String) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) ExpectNodePropString('\(id)', '\(prop)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    if let tf = __findIntersecting(in: w, rect: rect, of: NSTextField.self).first {{
        if tf.stringValue != expected {{
            __fail("step \(step) ExpectNodePropString('\(id)', '\(prop)'): expected '\(expected)', got '\(tf.stringValue)'")
        }}
        return
    }}
    if let btn = __findIntersecting(in: w, rect: rect, of: NSButton.self).first {{
        if btn.title != expected {{
            __fail("step \(step) ExpectNodePropString('\(id)', '\(prop)'): expected '\(expected)', got '\(btn.title)'")
        }}
        return
    }}
    __fail("step \(step) ExpectNodePropString('\(id)', '\(prop)'): unsupported node lookup")
}}

@MainActor
private func __expectPropBool(step: Int, win: NSWindow, id: String, prop: String, expected: Bool) {{
    __pump(6)
    guard let p = __liveProbes(mainWin: win, id: id).first, let w = p.window else {{
        __fail("step \(step) ExpectNodePropBool('\(id)', '\(prop)'): live node not found")
    }}
    let rect = p.convert(p.bounds, to: nil)
    if prop == "disabled", let ctrl = __findIntersecting(in: w, rect: rect, of: NSControl.self).first {{
        let actual = !ctrl.isEnabled
        if actual != expected {{
            __fail("step \(step) ExpectNodePropBool('\(id)', 'disabled'): expected \(expected), got \(actual)")
        }}
        return
    }}
    __fail("step \(step) ExpectNodePropBool('\(id)', '\(prop)'): unsupported node lookup")
}}

@main
struct ContractHarnessMain {{
    @MainActor
    static func main() {{
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        let win = __HeadlessWindow(
            contentRect: NSRect(x: 0, y: 0, width: 960, height: 960),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        win.isReleasedWhenClosed = false
        win.alphaValue = 0
        win.sharingType = .none
        {root_setup}
        win.contentView = hosting
        win.orderBack(nil)
        win.makeKey()
        NotificationCenter.default.addObserver(
            __MenuInterceptor.shared,
            selector: #selector(__MenuInterceptor.onBeginTracking(_:)),
            name: NSMenu.didBeginTrackingNotification,
            object: nil
        )
        __pump(10)
{steps_swift}        print("OK")
        exit(0)
    }}
}}
"##
    )
}

pub fn run_swiftui_contract(
    label: &str,
    app: &App,
    files: &BTreeMap<String, String>,
    steps: &[ContractStep],
) {
    if steps.is_empty() {
        return;
    }
    let Some(cfg) = swiftc_config() else {
        if allow_skip_native_tests() {
            return;
        }
        panic!("swiftc toolchain unavailable for headless SwiftUI contract test '{label}'");
    };
    let app_entry_file = format!("{}.swift", pascal_case(&app.name));
    let harness_src = generate_harness_main(app, files, steps);

    let mut hash_inputs: Vec<&[u8]> = Vec::new();
    for (name, body) in files {
        if name.ends_with(".swift") && name != &app_entry_file {
            hash_inputs.push(name.as_bytes());
            hash_inputs.push(body.as_bytes());
        }
    }
    hash_inputs.push(harness_src.as_bytes());
    let hash = fnv1a_hex(&hash_inputs);

    let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"),
    };
    let bin_dir = target_dir.join("swift-contract-bin");
    std::fs::create_dir_all(&bin_dir).expect("create swift-contract-bin dir");
    let safe_label = label.replace(['/', ':', ' '], "_");
    let bin_path = bin_dir.join(format!("{safe_label}-{hash}"));

    if !bin_path.is_file() {
        let _permit = acquire_permit(&cfg.semaphore);
        if !bin_path.is_file() {
            let src_dir = std::env::temp_dir().join(format!(
                "refinel_swift_contract_{}_{}_{}",
                std::process::id(),
                safe_label,
                &hash[..8]
            ));
            let _ = std::fs::remove_dir_all(&src_dir);
            std::fs::create_dir_all(&src_dir).expect("create swift contract src dir");
            let mut swift_paths = Vec::new();
            for (name, body) in files {
                if name.ends_with(".swift") && name != &app_entry_file {
                    let p = src_dir.join(name);
                    std::fs::write(&p, body).expect("write swift contract source");
                    swift_paths.push(p);
                }
            }
            let harness_path = src_dir.join("ContractHarnessMain.swift");
            std::fs::write(&harness_path, &harness_src).expect("write ContractHarnessMain.swift");
            swift_paths.push(harness_path);

            let tmp_bin = bin_dir.join(format!("{safe_label}-{hash}.{}.tmp", std::process::id()));
            let mut cmd = Command::new("/usr/bin/swiftc");
            cmd.arg("-Onone")
                .arg("-swift-version")
                .arg("6")
                .arg("-warnings-as-errors")
                .arg("-module-cache-path")
                .arg(&cfg.module_cache)
                .arg("-sdk")
                .arg(&cfg.sdk_path)
                .arg("-o")
                .arg(&tmp_bin);
            if let Some(pp) = &cfg.plugin_path {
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
                .expect("invoke swiftc for contract harness");
            let _ = std::fs::remove_dir_all(&src_dir);
            if !out.status.success() {
                let _ = std::fs::remove_file(&tmp_bin);
                panic!(
                    "swiftc failed compiling headless contract '{label}':\n{}\n--- HARNESS ---\n{harness_src}",
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            std::fs::rename(&tmp_bin, &bin_path).expect("move swift contract binary into cache");
        }
    }

    let mut child = Command::new(&bin_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to launch SwiftUI contract binary '{label}': {e}"));
    let mut stdout_pipe = child.stdout.take().expect("stdout pipe");
    let mut stderr_pipe = child.stderr.take().expect("stderr pipe");
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + RUN_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("wait failed for SwiftUI contract '{label}': {e}");
            }
        }
    };
    let stdout = String::from_utf8_lossy(&out_handle.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&err_handle.join().unwrap_or_default()).into_owned();
    match status {
        None => panic!(
            "SwiftUI headless contract '{label}' timed out after {:?}\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}",
            RUN_TIMEOUT
        ),
        Some(st) if !st.success() => panic!(
            "SwiftUI headless contract '{label}' failed (exit {:?}):\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}",
            st.code()
        ),
        Some(_) => {}
    }
}
