use crate::support::compose_typecheck;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static DEVKIT_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn unique_tmp_dir(prefix: &str) -> PathBuf {
    let id = DEVKIT_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}_{}_{id}", std::process::id()))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn swift_string_lit(s: &str) -> String {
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

fn kotlin_string_lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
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
        _ => repo_root().join("target"),
    };
    let cache = target_dir.join("swiftc-module-cache/parity-devkit");
    std::fs::create_dir_all(&cache).ok()?;
    Some((sdk, plugin, cache))
}

fn collect_swift_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_swift_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("swift") {
            out.push(path);
        }
    }
}

const SWIFT_DEVKIT_PRELUDE: &str = r##"import AppKit
import SwiftUI
import Foundation
import CoreText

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
private func __pump(_ ticks: Int = 6, step: TimeInterval = 0.01) {
    for _ in 0..<ticks {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: step))
        for w in NSApplication.shared.windows {
            w.contentView?.layoutSubtreeIfNeeded()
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
"##;

pub fn run_swift_devkit_layout_batch(
    cases: &[(String, serde_json::Value)],
    viewport_width: f64,
    viewport_height: f64,
) -> Option<Result<String, String>> {
    let (sdk, plugin, module_cache) = swiftc_config()?;
    let tmp_dir = unique_tmp_dir("refinel_parity_swift_devkit");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create swift devkit tmp dir");
    let font_path = tmp_dir.join("RefinelAhem.ttf");
    std::fs::write(&font_path, refinel_parity::ahem_font::ahem_ttf_bytes())
        .expect("write RefinelAhem.ttf");
    let input_json = serde_json::to_string(&cases.iter().cloned().collect::<BTreeMap<_, _>>())
        .expect("serialize devkit cases");
    let input_path = tmp_dir.join("cases.json");
    std::fs::write(&input_path, input_json).expect("write devkit cases json");
    let bin_path = tmp_dir.join("parity_swift_devkit");

    let mut harness = String::from(SWIFT_DEVKIT_PRELUDE);
    let _ = writeln!(
        harness,
        "\n@main\nstruct ParitySwiftDevKitMain {{\n    @MainActor\n    static func main() {{\n        let app = NSApplication.shared\n        app.setActivationPolicy(.prohibited)\n        let fontUrl = URL(fileURLWithPath: {})\n        CTFontManagerRegisterFontsForURL(fontUrl as CFURL, .process, nil)\n        let data = try! Data(contentsOf: URL(fileURLWithPath: {}))\n        let cases = try! JSONDecoder().decode([String: RuntimeSnapshot].self, from: data)\n        for (name, snapshot) in cases {{\n            let win = __ParityHeadlessWindow(contentRect: NSRect(x: 0, y: 0, width: {}, height: {}), styleMask: [.borderless], backing: .buffered, defer: false)\n            win.isReleasedWhenClosed = false\n            win.alphaValue = 0\n            win.sharingType = .none\n            let client = RefinelDevClient()\n            let hosting = NSHostingView(rootView: RefinelNodeRenderer(node: snapshot.tree, client: client, isRoot: true, applyRootSafeArea: false))\n            win.contentView = hosting\n            win.orderBack(nil)\n            __pump(8, step: 0.01)\n            let rects = __visibleRects(win: win)\n            let rectData = try! JSONSerialization.data(withJSONObject: rects, options: [.sortedKeys])\n            print(\"@@RECTS:\" + name + \":\" + String(decoding: rectData, as: UTF8.self))\n            win.orderOut(nil)\n            win.contentView = nil\n        }}\n    }}\n}}",
        swift_string_lit(&font_path.to_string_lossy()),
        swift_string_lit(&input_path.to_string_lossy()),
        viewport_width,
        viewport_height,
    );
    let harness_path = tmp_dir.join("DevKitLayoutHarnessMain.swift");
    std::fs::write(&harness_path, harness).expect("write devkit harness");

    let mut swift_paths: Vec<PathBuf> = vec![harness_path];
    collect_swift_files(
        &repo_root().join("swift/RefinelDevKit/Sources/RefinelDevKit"),
        &mut swift_paths,
    );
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
        .expect("invoke swiftc for devkit harness");
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Some(Err(format!("swiftc failed for devkit harness:\n{stderr}")));
    }
    let run = Command::new(&bin_path)
        .output()
        .expect("run swift devkit harness");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !run.status.success() {
        return Some(Err(format!(
            "swift devkit harness failed (status {:?}):\nSTDOUT:\n{}\nSTDERR:\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        )));
    }
    Some(Ok(String::from_utf8_lossy(&run.stdout).into_owned()))
}

pub fn run_android_devkit_layout_batch(
    cases: &[(String, serde_json::Value)],
    viewport_width: f64,
    viewport_height: f64,
) -> Option<Result<String, String>> {
    let tmp_dir = unique_tmp_dir("refinel_parity_android_devkit");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create android devkit tmp dir");
    let font_path = tmp_dir.join("RefinelAhem.ttf");
    std::fs::write(&font_path, refinel_parity::ahem_font::ahem_ttf_bytes())
        .expect("write RefinelAhem.ttf");
    let input_json = serde_json::to_string(&cases.iter().cloned().collect::<BTreeMap<_, _>>())
        .expect("serialize devkit cases");
    let input_path = tmp_dir.join("cases.json");
    std::fs::write(&input_path, input_json).expect("write devkit cases json");

    let mut test = String::new();
    test.push_str("package refinel.parity.devkitbatch\n\n");
    test.push_str("import android.graphics.Typeface\n");
    test.push_str("import androidx.compose.foundation.layout.Box\n");
    test.push_str("import androidx.compose.foundation.layout.requiredSize\n");
    test.push_str("import androidx.compose.runtime.getValue\n");
    test.push_str("import androidx.compose.runtime.mutableStateOf\n");
    test.push_str("import androidx.compose.runtime.setValue\n");
    test.push_str("import androidx.compose.ui.Modifier\n");
    test.push_str("import androidx.compose.ui.platform.testTag\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsNode\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsProperties\n");
    test.push_str("import androidx.compose.ui.semantics.getOrNull\n");
    test.push_str("import androidx.compose.ui.test.junit4.createComposeRule\n");
    test.push_str("import androidx.compose.ui.test.onRoot\n");
    test.push_str("import androidx.compose.ui.unit.dp\n");
    test.push_str("import dev.refinel.devkit.protocol.RefinelJson\n");
    test.push_str("import dev.refinel.devkit.protocol.RuntimeSnapshot\n");
    test.push_str("import dev.refinel.devkit.renderer.RefinelNodeRenderer\n");
    test.push_str("import dev.refinel.devkit.transport.RefinelConnectionState\n");
    test.push_str("import dev.refinel.devkit.transport.RefinelUiState\n");
    test.push_str("import org.json.JSONObject\n");
    test.push_str("import org.junit.Before\n");
    test.push_str("import org.junit.Rule\n");
    test.push_str("import org.junit.Test\n");
    test.push_str("import org.junit.runner.RunWith\n");
    test.push_str("import org.robolectric.RobolectricTestRunner\n");
    test.push_str("import org.robolectric.annotation.Config\n");
    test.push_str("import org.robolectric.annotation.GraphicsMode\n\n");
    test.push_str("@RunWith(RobolectricTestRunner::class)\n");
    let _ = writeln!(
        test,
        "@Config(sdk = [34], qualifiers = \"en-rUS-w{}dp-h{}dp-mdpi\")",
        viewport_width.round() as i64,
        viewport_height.round() as i64
    );
    test.push_str("@GraphicsMode(GraphicsMode.Mode.NATIVE)\n");
    test.push_str("class DevKitParityHarnessTest {\n");
    test.push_str("    @get:Rule\n    val rule = createComposeRule()\n\n");
    let _ = writeln!(
        test,
        "    private val __ahemPath = {}",
        kotlin_string_lit(&font_path.to_string_lossy())
    );
    let _ = writeln!(
        test,
        "    private val __casesPath = {}",
        kotlin_string_lit(&input_path.to_string_lossy())
    );
    test.push_str(r#"    @Suppress("UNCHECKED_CAST")
    private fun __registerAhemFont() {
        Typeface.create("sans-serif", Typeface.NORMAL)
        val tf = Typeface.createFromFile(java.io.File(__ahemPath))
        val cls = Typeface::class.java
        val field = cls.getDeclaredField("sSystemFontMap")
        field.isAccessible = true
        val raw = field.get(null)
        val map = raw as? MutableMap<String, Typeface>
        if (map != null) {
            try {
                map["RefinelAhem"] = tf
            } catch (_: Throwable) {
                val copy = HashMap<String, Typeface>(map)
                copy["RefinelAhem"] = tf
                field.set(null, copy)
            }
        } else {
            val copy = HashMap<String, Typeface>()
            copy["sans-serif"] = Typeface.DEFAULT
            copy["RefinelAhem"] = tf
            field.set(null, copy)
        }
    }

    @Before
    fun __setupFont() {
        __registerAhemFont()
    }

    private fun __collectLayoutRects(node: SemanticsNode, out: JSONObject, originX: Float, originY: Float) {
        val tag = node.config.getOrNull(SemanticsProperties.TestTag)
        if (tag != null && tag != "__viewport_anchor") {
            val b = node.boundsInRoot
            val rect = JSONObject()
            rect.put("x", (b.left - originX).toDouble())
            rect.put("y", (b.top - originY).toDouble())
            rect.put("width", (b.right - b.left).toDouble())
            rect.put("height", (b.bottom - b.top).toDouble())
            out.put(tag, rect)
        }
        for (child in node.children) {
            __collectLayoutRects(child, out, originX, originY)
        }
    }

    private fun __settleFrames() {
        repeat(8) {
            rule.mainClock.advanceTimeByFrame()
            rule.waitForIdle()
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            rule.waitForIdle()
        }
    }

    @Test
    fun batch() {
        val raw = java.io.File(__casesPath).readText()
        val cases = RefinelJson.decodeFromString<Map<String, RuntimeSnapshot>>(raw)
        rule.mainClock.autoAdvance = false
        val current = mutableStateOf(cases.values.first())
        rule.setContent {
            Box(modifier = Modifier.requiredSize("#);
    let _ = writeln!(
        test,
        "{}.dp, {}.dp).testTag(\"__viewport_anchor\")) {{\n                val snap = current.value\n                RefinelNodeRenderer(\n                    node = snap.tree,\n                    uiState = RefinelUiState(snapshot = snap, connectionState = RefinelConnectionState.Connected),\n                    isRoot = true,\n                )\n            }}\n        }}",
        viewport_width.round() as i64,
        viewport_height.round() as i64
    );
    test.push_str(r#"        __settleFrames()
        for ((name, snapshot) in cases) {
            current.value = snapshot
            __settleFrames()
            rule.waitForIdle()
            val root = rule.onRoot(useUnmergedTree = true).fetchSemanticsNode()
            val anchor = rule.onAllNodes(androidx.compose.ui.test.hasTestTag("__viewport_anchor"), useUnmergedTree = true)[0].fetchSemanticsNode().boundsInRoot
            val rects = JSONObject()
            __collectLayoutRects(root, rects, anchor.left, anchor.top)
            println("@@RECTS:" + name + ":" + rects.toString())
        }
    }
}
"#);

    let result = match compose_typecheck::try_run_compose_parity_batch(
        &[],
        "refinel.parity.devkitbatch.DevKitParityHarnessTest",
        &test,
        "devkit_parity",
    ) {
        Some(Ok(out)) => Ok(out),
        Some(Err(err)) => Err(err),
        None => Err("Compose Robolectric batch unavailable".to_string()),
    };
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Some(result)
}

pub fn parse_devkit_rects_output(
    label: &str,
    output: &str,
) -> BTreeMap<String, BTreeMap<String, refinel_parity::NodeRect>> {
    let mut out = BTreeMap::new();
    for line in output.lines() {
        let line = line.trim_end_matches('\r');
        let Some(rest) = line.strip_prefix("@@RECTS:") else {
            continue;
        };
        let Some((name, json)) = rest.split_once(':') else {
            panic!("{label}: malformed rects line: {line}");
        };
        let rects: BTreeMap<String, refinel_parity::NodeRect> = serde_json::from_str(json)
            .unwrap_or_else(|e| panic!("{label}/{name}: invalid rects JSON: {e}\n{json}"));
        out.insert(name.to_string(), rects);
    }
    out
}
