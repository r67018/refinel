use crate::support::parity_swift::{
    app_text_ids, pascal_case, patch_swift_storage_get, swift_active_screen_fn, swift_async_log_fn,
    swift_state_fn, swift_string_lit, swift_text_bindings,
};
use refinel_codegen::compile_swiftui;
use refinel_core::ast::App;
use refinel_parity::{LayoutApp, TraceApp, TraceStep};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static CATALYST_HARNESS_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn unique_tmp_dir(prefix: &str) -> PathBuf {
    let id = CATALYST_HARNESS_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}_{}_{id}", std::process::id()))
}

struct CatalystConfig {
    sdk: String,
    target_triple: String,
    plugin: Option<PathBuf>,
    module_cache: PathBuf,
}

fn catalyst_config() -> Option<CatalystConfig> {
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
    let ios_support = Path::new(&sdk).join("System/iOSSupport/System/Library/Frameworks");
    if !ios_support.is_dir() {
        return None;
    }
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => return None,
    };
    let target_triple = format!("{arch}-apple-ios17.0-macabi");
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
    let cache = target_dir.join("swiftc-module-cache/parity-catalyst");
    std::fs::create_dir_all(&cache).ok()?;
    Some(CatalystConfig {
        sdk,
        target_triple,
        plugin,
        module_cache: cache,
    })
}

const CATALYST_PRELUDE: &str = r##"import UIKit
import SwiftUI
import Foundation
import CoreText

private func __realSwiftId<V: View, ID: Hashable>(_ view: V, _ value: ID) -> some View {
    view.id(value)
}

@MainActor
private enum __ParityProbeRegistry {
    static let all = NSHashTable<__ParityProbeUIView>.weakObjects()
}

@MainActor
private final class __ParityProbeUIView: UIView {
    var nodeId: String
    init(nodeId: String) {
        self.nodeId = nodeId
        super.init(frame: .zero)
        __ParityProbeRegistry.all.add(self)
    }
    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }
    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }
}

private struct __ParityIdProbe: UIViewRepresentable {
    let nodeId: String
    func makeUIView(context: Context) -> __ParityProbeUIView {
        __ParityProbeUIView(nodeId: nodeId)
    }
    func updateUIView(_ uiView: __ParityProbeUIView, context: Context) {
        uiView.nodeId = nodeId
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

@MainActor
private var __parityWindows: [UIWindow] = []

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
        for w in __parityWindows {
            w.layoutIfNeeded()
            w.rootViewController?.view.layoutIfNeeded()
        }
    }
}

@MainActor
private func __isProbeVisible(_ obj: __ParityProbeUIView) -> Bool {
    guard let win = obj.window else { return false }
    var cur: UIView? = obj
    var alpha: CGFloat = 1.0
    while let v = cur, v !== win {
        if v.isHidden { return false }
        alpha *= v.alpha
        cur = v.superview
    }
    return alpha > 0.001
}

@MainActor
private func __liveProbes(mainWin: UIWindow, id: String) -> [__ParityProbeUIView] {
    var out: [__ParityProbeUIView] = []
    for obj in __ParityProbeRegistry.all.allObjects {
        guard obj.nodeId == id || obj.nodeId.hasPrefix(id + "#") else { continue }
        guard obj.window === mainWin else { continue }
        if !__isProbeVisible(obj) { continue }
        out.append(obj)
    }
    return out
}

@MainActor
private func __visibleNodeIds(win: UIWindow) -> [String] {
    var ids = Set<String>()
    for obj in __ParityProbeRegistry.all.allObjects {
        guard obj.window === win else { continue }
        if !__isProbeVisible(obj) { continue }
        ids.insert(obj.nodeId)
    }
    return ids.sorted()
}

@MainActor
private func __visibleRects(win: UIWindow) -> [String: [String: Double]] {
    var out: [String: [String: Double]] = [:]
    for obj in __ParityProbeRegistry.all.allObjects {
        guard obj.window === win else { continue }
        if !__isProbeVisible(obj) { continue }
        let rect = obj.convert(obj.bounds, to: win)
        out[obj.nodeId] = [
            "x": Double(rect.minX),
            "y": Double(rect.minY),
            "width": Double(rect.width),
            "height": Double(rect.height),
        ]
    }
    return out
}

@MainActor
private func __collectViews<T: UIView>(in root: UIView, of type: T.Type, into out: inout [T]) {
    if let match = root as? T {
        out.append(match)
    }
    for sub in root.subviews {
        __collectViews(in: sub, of: type, into: &out)
    }
}

@MainActor
private func __collectAllViews(in root: UIView, into out: inout [UIView], depth: Int = 0) {
    out.append(root)
    for sub in root.subviews {
        __collectAllViews(in: sub, into: &out, depth: depth + 1)
    }
}

@MainActor
private func __findIntersectingViews(in win: UIWindow, rect: CGRect) -> [(UIView, Int)] {
    guard let root = win.rootViewController?.view else { return [] }
    var all: [UIView] = []
    __collectAllViews(in: root, into: &all)
    var out: [(UIView, Int)] = []
    for (idx, v) in all.enumerated() {
        if v.isHidden || v.alpha <= 0.001 { continue }
        let vr = v.convert(v.bounds, to: win)
        if vr.intersects(rect.insetBy(dx: -2, dy: -2)) {
            out.append((v, idx))
        }
    }
    return out
}


@MainActor
private func __accessibilityElements(in win: UIWindow) -> [NSObject] {
    guard let root = win.rootViewController?.view else { return [] }
    var out: [NSObject] = []
    var visited = Set<ObjectIdentifier>()
    func walk(_ v: UIView) {
        let key = ObjectIdentifier(v)
        if visited.contains(key) { return }
        visited.insert(key)
        if let elems = v.accessibilityElements {
            for e in elems {
                if let obj = e as? NSObject, !(obj is UIView) {
                    out.append(obj)
                }
            }
        }
        for s in v.subviews { walk(s) }
    }
    walk(root)
    return out
}

@MainActor
private func __accessibilityFrame(_ el: NSObject) -> CGRect? {
    if let el = el as? UIAccessibilityElement {
        return el.accessibilityFrame
    }
    return (el.value(forKey: "accessibilityFrame") as? NSValue)?.cgRectValue
}

@MainActor
private func __accessibilityTraits(_ el: NSObject) -> UIAccessibilityTraits {
    if let el = el as? UIAccessibilityElement {
        return el.accessibilityTraits
    }
    return UIAccessibilityTraits(rawValue: (el.value(forKey: "accessibilityTraits") as? UInt64) ?? 0)
}

@MainActor
private func __activateAccessibility(in win: UIWindow, rect: CGRect) -> Bool {
    let elems = __accessibilityElements(in: win)
    let center = CGPoint(x: rect.midX, y: rect.midY)
    var candidates: [(NSObject, Bool)] = []
    for el in elems {
        guard let f = __accessibilityFrame(el) else { continue }
        if f.midX <= 0 && f.midY <= 0 && f.width <= 0 && f.height <= 0 { continue }
        if f.contains(center) || rect.contains(CGPoint(x: f.midX, y: f.midY)) || rect.intersects(f.insetBy(dx: -1, dy: -1)) {
            let traits = __accessibilityTraits(el)
            let interactive = traits.contains(.button) || traits.contains(.toggleButton) || traits.contains(.selected)
            candidates.append((el, interactive))
        }
    }
    candidates.sort { ($0.1 ? 0 : 1) < ($1.1 ? 0 : 1) }
    for (el, _) in candidates {
        if el.accessibilityActivate() { return true }
    }
    return false
}

@MainActor
private func __tap(win: UIWindow, id: String) {
    __pump(4)
    guard let p = __liveProbes(mainWin: win, id: id).first else {
        __parityFail("Tap('\(id)'): live node not found")
    }
    let rect = p.convert(p.bounds, to: win)
    let hits = __findIntersectingViews(in: win, rect: rect)

    // Prefer native UIControls whose frames intersect the node.
    for (v, _) in hits.reversed() {
        if let button = v as? UIButton, !button.isHidden, button.isEnabled {
            button.sendActions(for: .touchUpInside)
            __pump(6)
            return
        }
    }
    for (v, _) in hits.reversed() {
        if let sw = v as? UISwitch, sw.isEnabled {
            sw.setOn(!sw.isOn, animated: false)
            sw.sendActions(for: .valueChanged)
            __pump(6)
            return
        }
        if let slider = v as? UISlider, slider.isEnabled {
            slider.sendActions(for: .touchUpInside)
            __pump(6)
            return
        }
        if let stepper = v as? UIStepper, stepper.isEnabled {
            stepper.sendActions(for: .valueChanged)
            __pump(6)
            return
        }
    }

    // Fall back to SwiftUI's accessibility activation for custom-rendered controls.
    if __activateAccessibility(in: win, rect: rect) {
        __pump(6)
        return
    }
    __parityFail("Tap('\(id)'): no activatable control found")
}

@MainActor
private func __toggle(win: UIWindow, id: String) {
    __pump(4)
    guard let p = __liveProbes(mainWin: win, id: id).first else {
        __parityFail("ToggleControl('\(id)'): live node not found")
    }
    let rect = p.convert(p.bounds, to: win)
    let hits = __findIntersectingViews(in: win, rect: rect)
    for (v, _) in hits.reversed() {
        if let sw = v as? UISwitch, sw.isEnabled {
            sw.setOn(!sw.isOn, animated: false)
            sw.sendActions(for: .valueChanged)
            __pump(6)
            return
        }
    }
    if __activateAccessibility(in: win, rect: rect) {
        __pump(6)
        return
    }
    __parityFail("ToggleControl('\(id)'): toggle control not found")
}

@MainActor
private func __inputText(win: UIWindow, id: String, value: String) {
    __pump(4)
    guard let p = __liveProbes(mainWin: win, id: id).first else {
        __parityFail("InputText('\(id)'): live node not found")
    }
    let rect = p.convert(p.bounds, to: win)
    let hits = __findIntersectingViews(in: win, rect: rect)
    for (v, _) in hits.reversed() {
        if let tf = v as? UITextField, tf.isEnabled, !tf.isHidden {
            tf.becomeFirstResponder()
            tf.text = value
            tf.sendActions(for: .editingChanged)
            __pump(6)
            return
        }
    }
    for (v, _) in hits.reversed() {
        if let tv = v as? UITextView, tv.isEditable, !tv.isHidden {
            tv.becomeFirstResponder()
            tv.text = value
            tv.delegate?.textViewDidChange?(tv)
            __pump(6)
            return
        }
    }
    __parityFail("InputText('\(id)'): no editable field found")
}

@MainActor
private func __advanceTime(win: UIWindow, ms: UInt64) {
    let end = Date(timeIntervalSinceNow: Double(ms) / 1000.0)
    while Date() < end {
        let next = min(end, Date(timeIntervalSinceNow: 0.01))
        RunLoop.main.run(until: next)
        win.layoutIfNeeded()
        win.rootViewController?.view.layoutIfNeeded()
    }
    __pump(2)
}
"##;

fn write_catalyst_case_sources(
    tmp_dir: &Path,
    case_name: &str,
    app: &App,
    idx: usize,
) -> Result<(), String> {
    let prefix = format!("P{idx}");
    let bundle =
        compile_swiftui(app).map_err(|e| format!("compile_swiftui failed for {case_name}: {e}"))?;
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
        std::fs::write(tmp_dir.join(format!("case{idx}_{name}")), prefixed)
            .map_err(|e| format!("write catalyst source: {e}"))?;
    }
    Ok(())
}

fn compile_and_run_catalyst(
    config: &CatalystConfig,
    tmp_dir: &Path,
    extra_sources: &str,
) -> Result<String, String> {
    let app_dir = tmp_dir.join("ParityHarness.app");
    let macos_dir = app_dir.join("Contents/MacOS");
    std::fs::create_dir_all(&macos_dir).map_err(|e| format!("create app bundle: {e}"))?;
    let bin_path = macos_dir.join("ParityHarness");
    let info_plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>ParityHarness</string>
  <key>CFBundleIdentifier</key><string>dev.refinel.parity.catalyst</string>
  <key>CFBundleName</key><string>ParityHarness</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
</dict>
</plist>
"#;
    std::fs::write(app_dir.join("Contents/Info.plist"), info_plist)
        .map_err(|e| format!("write Info.plist: {e}"))?;
    let harness_path = tmp_dir.join("CatalystHarnessMain.swift");
    std::fs::write(&harness_path, extra_sources).map_err(|e| format!("write harness: {e}"))?;

    let mut swift_paths = Vec::new();
    for entry in std::fs::read_dir(tmp_dir).map_err(|e| format!("read tmp dir: {e}"))? {
        let path = entry.map_err(|e| format!("tmp entry: {e}"))?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("swift") {
            swift_paths.push(path);
        }
    }
    swift_paths.sort();

    let ios_support = Path::new(&config.sdk).join("System/iOSSupport/System/Library/Frameworks");
    let mut cmd = Command::new("/usr/bin/swiftc");
    cmd.arg("-Onone")
        .arg("-swift-version")
        .arg("6")
        .arg("-warnings-as-errors")
        .arg("-parse-as-library")
        .arg("-module-cache-path")
        .arg(&config.module_cache)
        .arg("-sdk")
        .arg(&config.sdk)
        .arg("-target")
        .arg(&config.target_triple)
        .arg("-F")
        .arg(&ios_support)
        .arg("-Xlinker")
        .arg("-rpath")
        .arg("-Xlinker")
        .arg("/System/iOSSupport/System/Library/Frameworks")
        .arg("-o")
        .arg(&bin_path);
    if let Some(pp) = &config.plugin {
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
        .expect("invoke swiftc for catalyst harness");
    if !out.status.success() {
        return Err(format!(
            "swiftc failed for catalyst harness:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let run = Command::new(&bin_path)
        .output()
        .expect("run catalyst harness");
    if !run.status.success() {
        return Err(format!(
            "catalyst harness failed (status {:?}):\nSTDOUT:\n{}\nSTDERR:\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&run.stdout).into_owned())
}

fn catalyst_scene_footer() -> &'static str {
    r#"
@MainActor
final class __ParitySceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options connectionOptions: UIScene.ConnectionOptions) {
        guard let ws = scene as? UIWindowScene else { exit(2) }
        __runParityBatch(scene: ws)
        exit(0)
    }
}

@MainActor
final class __ParityAppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey : Any]? = nil) -> Bool {
        true
    }
    func application(_ application: UIApplication, configurationForConnecting connectingSceneSession: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let config = UISceneConfiguration(name: "Default Configuration", sessionRole: connectingSceneSession.role)
        config.delegateClass = __ParitySceneDelegate.self
        return config
    }
}

@main
struct ParityCatalystMain {
    @MainActor
    static func main() {
        let _ = UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(__ParityAppDelegate.self))
    }
}
"#
}

pub fn run_catalyst_layout_batch(
    cases: &[LayoutApp],
    apps: &[App],
    viewport_width: f64,
    viewport_height: f64,
) -> Option<Result<String, String>> {
    let config = catalyst_config()?;
    let tmp_dir = unique_tmp_dir("refinel_parity_catalyst_layout");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create catalyst layout tmp dir");
    let font_path = tmp_dir.join("RefinelAhem.ttf");
    std::fs::write(&font_path, refinel_parity::ahem_font::ahem_ttf_bytes())
        .expect("write RefinelAhem.ttf");

    for (idx, (case, app)) in cases.iter().zip(apps.iter()).enumerate() {
        if let Err(err) = write_catalyst_case_sources(&tmp_dir, &case.name, app, idx) {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Some(Err(err));
        }
    }

    let mut harness = String::from(CATALYST_PRELUDE);
    harness.push('\n');
    for (idx, app) in apps.iter().enumerate() {
        let prefix = format!("P{idx}");
        let store_ty = format!("{prefix}RefinelAppStore");
        harness.push_str(&swift_active_screen_fn(app, idx));
        harness.push_str(&swift_state_fn(app, idx));
        let _ = writeln!(
            harness,
            "@MainActor\nprivate func __layoutSnapshot{idx}(step: Int, win: UIWindow, store: {store_ty}) -> [String: Any] {{\n    return [\"step\": step, \"state\": __state{idx}(store), \"rects\": __visibleRects(win: win)]\n}}"
        );
    }

    harness.push_str(&format!(
        "@MainActor\nprivate func __runParityBatch(scene: UIWindowScene) {{\n    let __fontUrl = URL(fileURLWithPath: {})\n    CTFontManagerRegisterFontsForURL(__fontUrl as CFURL, .process, nil)\n",
        swift_string_lit(&font_path.to_string_lossy())
    ));
    for (idx, case) in cases.iter().enumerate() {
        let prefix = format!("P{idx}");
        harness.push_str("    do {\n");
        let _ = writeln!(
            harness,
            "        let win = UIWindow(windowScene: scene)\n        win.frame = CGRect(x: 0, y: 0, width: {viewport_width}, height: {viewport_height})\n        win.alpha = 0\n        let store = {prefix}RefinelAppStore()\n        let hosting = UIHostingController(rootView: {prefix}RefinelRootView(store: store))\n        win.rootViewController = hosting\n        win.makeKeyAndVisible()\n        win.alpha = 0\n        __parityWindows.append(win)\n        hosting.view.frame = CGRect(x: 0, y: 0, width: {viewport_width}, height: {viewport_height})\n        __pump(8, step: 0.01)\n        var snaps: [Any] = []\n        var step = 0\n"
        );
        for step in &case.steps {
            match step {
                TraceStep::InspectState => harness.push_str("        __pump(2, step: 0.01)\n"),
                TraceStep::Tap { node_id } => {
                    let _ = writeln!(
                        harness,
                        "        __tap(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::ToggleControl { node_id } => {
                    let _ = writeln!(
                        harness,
                        "        __toggle(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::InputText { node_id, value } => {
                    let _ = writeln!(
                        harness,
                        "        __inputText(win: win, id: {}, value: {})",
                        swift_string_lit(node_id),
                        swift_string_lit(value)
                    );
                }
                TraceStep::AdvanceTimeMs { ms } => {
                    let _ = writeln!(harness, "        __advanceTime(win: win, ms: {ms})");
                }
            }
            let _ = writeln!(
                harness,
                "        snaps.append(__layoutSnapshot{idx}(step: step, win: win, store: store))\n        step += 1"
            );
        }
        let _ = writeln!(
            harness,
            "        let data = try! JSONSerialization.data(withJSONObject: snaps, options: [.sortedKeys])\n        print(\"@@CASE:{}:\" + String(decoding: data, as: UTF8.self))\n        win.isHidden = true\n        win.rootViewController = nil\n        __parityWindows.removeAll {{ $0 === win }}\n    }}",
            case.name
        );
    }
    harness.push_str("    fflush(stdout)\n}\n");
    harness.push_str(catalyst_scene_footer());

    let result = compile_and_run_catalyst(&config, &tmp_dir, &harness);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Some(result)
}

pub fn run_catalyst_trace_batch(
    cases: &[TraceApp],
    apps: &[App],
) -> Option<Result<String, String>> {
    let config = catalyst_config()?;
    let tmp_dir = unique_tmp_dir("refinel_parity_catalyst_trace");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create catalyst trace tmp dir");
    let font_path = tmp_dir.join("RefinelAhem.ttf");
    std::fs::write(&font_path, refinel_parity::ahem_font::ahem_ttf_bytes())
        .expect("write RefinelAhem.ttf");

    for (idx, (case, app)) in cases.iter().zip(apps.iter()).enumerate() {
        if let Err(err) = write_catalyst_case_sources(&tmp_dir, &case.name, app, idx) {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Some(Err(err));
        }
    }

    let mut harness = String::from(CATALYST_PRELUDE);
    harness.push('\n');
    for (idx, (case, app)) in cases.iter().zip(apps.iter()).enumerate() {
        let prefix = format!("P{idx}");
        let store_ty = format!("{prefix}RefinelAppStore");
        let bindings = swift_text_bindings(app, &prefix);
        for text_node in app_text_ids(app) {
            if !bindings.iter().any(|b| b.node_id == text_node) {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Some(Err(format!(
                    "parity catalyst harness cannot evaluate text value for node '{}' in {}",
                    text_node, case.name
                )));
            }
        }
        harness.push_str(&swift_active_screen_fn(app, idx));
        harness.push_str(&swift_state_fn(app, idx));
        harness.push_str(&swift_async_log_fn(app, idx));
        let _ = writeln!(
            harness,
            "@MainActor\nprivate func __snapshot{idx}(step: Int, win: UIWindow, store: {store_ty}) -> [String: Any] {{"
        );
        harness.push_str("    let ids = __visibleNodeIds(win: win)\n    let idSet = Set(ids)\n    var texts: [String: String] = [:]\n");
        for b in &bindings {
            let _ = writeln!(
                harness,
                "    if idSet.contains({}) {{ texts[{}] = {} }}",
                swift_string_lit(&b.node_id),
                swift_string_lit(&b.node_id),
                b.expr
            );
        }
        let _ = writeln!(
            harness,
            "    return [\"step\": step, \"active_screen\": __activeScreen{idx}(store), \"can_go_back\": store.canGoBack, \"state\": __state{idx}(store), \"visible_ids\": ids, \"texts\": texts, \"async_log\": __asyncLog{idx}(store)]\n}}"
        );
    }

    harness.push_str(&format!(
        "@MainActor\nprivate func __runParityBatch(scene: UIWindowScene) {{\n    let __fontUrl = URL(fileURLWithPath: {})\n    CTFontManagerRegisterFontsForURL(__fontUrl as CFURL, .process, nil)\n",
        swift_string_lit(&font_path.to_string_lossy())
    ));
    for (idx, case) in cases.iter().enumerate() {
        let prefix = format!("P{idx}");
        harness.push_str("    do {\n");
        let _ = writeln!(
            harness,
            "        let win = UIWindow(windowScene: scene)\n        win.frame = CGRect(x: 0, y: 0, width: 900, height: 900)\n        win.alpha = 0\n        let store = {prefix}RefinelAppStore()\n        let hosting = UIHostingController(rootView: {prefix}RefinelRootView(store: store))\n        win.rootViewController = hosting\n        win.makeKeyAndVisible()\n        win.alpha = 0\n        __parityWindows.append(win)\n        __pump(8, step: 0.01)\n        var snaps: [Any] = []\n        var step = 0\n"
        );
        for step in &case.steps {
            match step {
                TraceStep::InspectState => harness.push_str("        __pump(2, step: 0.01)\n"),
                TraceStep::Tap { node_id } => {
                    let _ = writeln!(
                        harness,
                        "        __tap(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::ToggleControl { node_id } => {
                    let _ = writeln!(
                        harness,
                        "        __toggle(win: win, id: {})",
                        swift_string_lit(node_id)
                    );
                }
                TraceStep::InputText { node_id, value } => {
                    let _ = writeln!(
                        harness,
                        "        __inputText(win: win, id: {}, value: {})",
                        swift_string_lit(node_id),
                        swift_string_lit(value)
                    );
                }
                TraceStep::AdvanceTimeMs { ms } => {
                    let _ = writeln!(harness, "        __advanceTime(win: win, ms: {ms})");
                }
            }
            let _ = writeln!(
                harness,
                "        snaps.append(__snapshot{idx}(step: step, win: win, store: store))\n        step += 1"
            );
        }
        let _ = writeln!(
            harness,
            "        let data = try! JSONSerialization.data(withJSONObject: snaps, options: [.sortedKeys])\n        print(\"@@CASE:{}:\" + String(decoding: data, as: UTF8.self))\n        win.isHidden = true\n        win.rootViewController = nil\n        __parityWindows.removeAll {{ $0 === win }}\n    }}",
            case.name
        );
    }
    harness.push_str("    fflush(stdout)\n}\n");
    harness.push_str(catalyst_scene_footer());

    let result = compile_and_run_catalyst(&config, &tmp_dir, &harness);
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Some(result)
}
