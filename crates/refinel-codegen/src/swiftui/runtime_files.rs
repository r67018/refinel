use refinel_core::ast::{App, EnumDecl, FnDecl, RecordDecl, Screen, TokenCategory, ValueType};
use refinel_core::sexpr::format_number;
use refinel_core::{CompileError, TargetId, capability_supported_on, topo_sort_deriveds};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::expr::*;
use super::screen::*;

pub(crate) fn emit_layout_file() -> String {
    include_str!("templates/RefinelLayout.swift").to_string()
}

pub(crate) fn emit_icons_file() -> String {
    include_str!("templates/RefinelIcons.swift").to_string()
}

pub(crate) fn emit_logic_file(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();
    out.push_str("import Foundation\n\n");

    // Result type without Swift Error conformance requirement on E
    out.push_str("public enum RefinelResult<T: Equatable, E: Equatable>: Equatable {\n");
    out.push_str("    case ok(T)\n");
    out.push_str("    case err(E)\n\n");
    out.push_str("    public var isOk: Bool {\n");
    out.push_str("        if case .ok = self { return true }\n");
    out.push_str("        return false\n");
    out.push_str("    }\n\n");
    out.push_str("    public var isErr: Bool { !isOk }\n\n");
    out.push_str("    public func unwrapOr(_ defaultValue: T) -> T {\n");
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return v\n");
    out.push_str("        case .err: return defaultValue\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public func mapOk<U: Equatable>(_ transform: (T) -> U) -> RefinelResult<U, E> {\n",
    );
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return .ok(transform(v))\n");
    out.push_str("        case .err(let e): return .err(e)\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public func mapErr<F: Equatable>(_ transform: (E) -> F) -> RefinelResult<T, F> {\n",
    );
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return .ok(v)\n");
    out.push_str("        case .err(let e): return .err(transform(e))\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    public func andThen<U: Equatable>(_ transform: (T) -> RefinelResult<U, E>) -> RefinelResult<U, E> {\n");
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return transform(v)\n");
    out.push_str("        case .err(let e): return .err(e)\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    // Comparable key protocol supporting Int, Double, String, Bool
    out.push_str("public protocol RefinelSortKey {\n");
    out.push_str("    static func refinelLessThan(_ lhs: Self, _ rhs: Self) -> Bool\n");
    out.push_str("}\n");
    out.push_str("extension Int: RefinelSortKey { public static func refinelLessThan(_ lhs: Int, _ rhs: Int) -> Bool { lhs < rhs } }\n");
    out.push_str("extension Double: RefinelSortKey { public static func refinelLessThan(_ lhs: Double, _ rhs: Double) -> Bool { lhs < rhs } }\n");
    out.push_str("extension String: RefinelSortKey { public static func refinelLessThan(_ lhs: String, _ rhs: String) -> Bool { lhs < rhs } }\n");
    out.push_str("extension Bool: RefinelSortKey { public static func refinelLessThan(_ lhs: Bool, _ rhs: Bool) -> Bool { !lhs && rhs } }\n\n");

    // Pure runtime helpers
    out.push_str("public enum RefinelRuntime {\n");
    out.push_str(
        "    public static func parseInt(_ raw: String) -> RefinelResult<Int, String> {\n",
    );
    out.push_str("        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)\n");
    out.push_str("        if let v = Int(trimmed) { return .ok(v) }\n");
    out.push_str("        return .err(\"invalid integer: \\(trimmed)\")\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func parseFloat(_ raw: String) -> RefinelResult<Double, String> {\n",
    );
    out.push_str("        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)\n");
    out.push_str("        if let v = Double(trimmed), v.isFinite { return .ok(v) }\n");
    out.push_str("        return .err(\"invalid float: \\(trimmed)\")\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func strContains(_ s: String, _ sub: String) -> Bool {\n");
    out.push_str("        sub.isEmpty || s.contains(sub)\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func substring(_ s: String, _ start: Int, _ end: Int) -> String {\n",
    );
    out.push_str("        let scalars = Array(s.unicodeScalars)\n");
    out.push_str("        let n = scalars.count\n");
    out.push_str("        let lo = Swift.min(Swift.max(start, 0), n)\n");
    out.push_str("        let hi = Swift.min(Swift.max(end, lo), n)\n");
    out.push_str("        return String(String.UnicodeScalarView(scalars[lo..<hi]))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func indexOf(_ s: String, _ needle: String) -> Int {\n");
    out.push_str("        if needle.isEmpty { return 0 }\n");
    out.push_str("        let hay = Array(s.unicodeScalars)\n");
    out.push_str("        let pat = Array(needle.unicodeScalars)\n");
    out.push_str("        if pat.count > hay.count { return -1 }\n");
    out.push_str("        let limit = hay.count - pat.count\n");
    out.push_str("        for i in 0...limit {\n");
    out.push_str("            var matched = true\n");
    out.push_str("            for j in 0..<pat.count {\n");
    out.push_str("                if hay[i + j] != pat[j] {\n");
    out.push_str("                    matched = false\n");
    out.push_str("                    break\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("            if matched { return i }\n");
    out.push_str("        }\n");
    out.push_str("        return -1\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func split(_ s: String, _ sep: String) -> [String] {\n");
    out.push_str("        if sep.isEmpty {\n");
    out.push_str("            return [\"\"] + s.map { String($0) } + [\"\"]\n");
    out.push_str("        }\n");
    out.push_str("        return s.components(separatedBy: sep)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func sortBy<T, K: RefinelSortKey>(_ items: [T], _ keyFn: (T) -> K) -> [T] {\n");
    out.push_str("        let keyed = items.enumerated().map { (idx: $0.offset, item: $0.element, key: keyFn($0.element)) }\n");
    out.push_str("        return keyed.sorted { a, b in\n");
    out.push_str("            if K.refinelLessThan(a.key, b.key) { return true }\n");
    out.push_str("            if K.refinelLessThan(b.key, a.key) { return false }\n");
    out.push_str("            return a.idx < b.idx\n");
    out.push_str("        }.map { $0.item }\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func sortByDesc<T, K: RefinelSortKey>(_ items: [T], _ keyFn: (T) -> K) -> [T] {\n");
    out.push_str("        let keyed = items.enumerated().map { (idx: $0.offset, item: $0.element, key: keyFn($0.element)) }\n");
    out.push_str("        return keyed.sorted { a, b in\n");
    out.push_str("            if K.refinelLessThan(b.key, a.key) { return true }\n");
    out.push_str("            if K.refinelLessThan(a.key, b.key) { return false }\n");
    out.push_str("            return a.idx < b.idx\n");
    out.push_str("        }.map { $0.item }\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func nth<T>(_ items: [T], _ index: Int) -> T? {\n");
    out.push_str("        guard index >= 0 && index < items.count else { return nil }\n");
    out.push_str("        return items[index]\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func append<T>(_ items: [T], _ item: T) -> [T] {\n");
    out.push_str("        var copy = items\n");
    out.push_str("        copy.append(item)\n");
    out.push_str("        return copy\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func take<T>(_ items: [T], _ count: Int) -> [T] {\n");
    out.push_str("        Array(items.prefix(Swift.max(0, count)))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func drop<T>(_ items: [T], _ count: Int) -> [T] {\n");
    out.push_str("        Array(items.dropFirst(Swift.max(0, count)))\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func clamp<T: Comparable>(_ value: T, _ low: T, _ high: T) -> T {\n",
    );
    out.push_str("        Swift.min(Swift.max(value, low), high)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func clampToInt32(_ x: Double) -> Int {\n");
    out.push_str("        if x.isNaN { return 0 }\n");
    out.push_str("        if x >= 2_147_483_647.0 { return 2_147_483_647 }\n");
    out.push_str("        if x <= -2_147_483_648.0 { return -2_147_483_648 }\n");
    out.push_str("        return Int(x)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func floor(_ x: Double) -> Int {\n");
    out.push_str("        clampToInt32(x.rounded(.down))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func ceil(_ x: Double) -> Int {\n");
    out.push_str("        clampToInt32(x.rounded(.up))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func round(_ x: Double) -> Int {\n");
    out.push_str("        if x.isNaN { return 0 }\n");
    out.push_str("        if !x.isFinite { return clampToInt32(x) }\n");
    out.push_str("        let t = x.rounded(.towardZero)\n");
    out.push_str("        let sign: Double = x < 0.0 ? -1.0 : (x > 0.0 ? 1.0 : 0.0)\n");
    out.push_str("        let r = Swift.abs(x - t) >= 0.5 ? t + sign : t\n");
    out.push_str("        return clampToInt32(r)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func sqrt(_ x: Double) -> Double {\n");
    out.push_str("        if !x.isFinite || x < 0.0 { return 0.0 }\n");
    out.push_str("        let r = x.squareRoot()\n");
    out.push_str("        return r.isFinite ? r : 0.0\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func pow(_ base: Double, _ exp: Double) -> Double {\n");
    out.push_str("        let r = Foundation.pow(base, exp)\n");
    out.push_str("        return r.isFinite ? r : 0.0\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func optionUnwrapOr<T>(_ opt: T?, _ defaultValue: T) -> T {\n");
    out.push_str("        opt ?? defaultValue\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func optionMap<T, U>(_ opt: T?, _ transform: (T) -> U) -> U? {\n",
    );
    out.push_str("        opt.map(transform)\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func optionAndThen<T, U>(_ opt: T?, _ transform: (T) -> U?) -> U? {\n",
    );
    out.push_str("        opt.flatMap(transform)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func keyedItems<T, K: Hashable>(_ xs: [T], _ keyFn: (T) -> K) -> [RefinelKeyedItem<K, T>] {\n");
    out.push_str("        xs.map { RefinelKeyedItem(id: keyFn($0), value: $0) }\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func indexedItems<T>(_ xs: [T]) -> [RefinelKeyedItem<Int, T>] {\n",
    );
    out.push_str(
        "        xs.enumerated().map { RefinelKeyedItem(id: $0.offset, value: $0.element) }\n",
    );
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("public struct RefinelKeyedItem<K: Hashable, V>: Identifiable {\n");
    out.push_str("    public let id: K\n");
    out.push_str("    public let value: V\n");
    out.push_str("    public init(id: K, value: V) {\n");
    out.push_str("        self.id = id\n");
    out.push_str("        self.value = value\n");
    out.push_str("    }\n");
    out.push_str("}\n");

    for rec in &app.records {
        out.push('\n');
        emit_record_struct(&mut out, rec);
    }

    for en in &app.enums {
        out.push('\n');
        emit_enum_decl(&mut out, en);
    }

    if !app.functions.is_empty() {
        out.push_str("\npublic enum RefinelLogic {\n");
        let ctx = EmitCtx {
            app,
            screen: None,
            auto_await: false,
            shared_store_prefix: None,
            current_view_id_expr: None,
            loop_entries: &[],
            ancestor_scroll_v: false,
            ancestor_scroll_h: false,
            parent_flex_axis: None,
            in_pure_fn: true,
            local_names: &[],
            inherited_typography: None,
        };
        for f in &app.functions {
            emit_pure_fn(&mut out, f, &ctx, "public static ", 1)?;
            out.push('\n');
        }
        out.push_str("}\n");
    }

    Ok(out)
}

pub(crate) fn emit_record_struct(out: &mut String, rec: &RecordDecl) {
    let type_name = swift_type_ident(&rec.name);
    let _ = writeln!(out, "public struct {type_name}: Equatable {{");
    for f in &rec.fields {
        let fname = swift_ident(&f.name);
        let fty = swift_type(&f.ty);
        let _ = writeln!(out, "    public var {fname}: {fty}");
    }
    let init_params: Vec<String> = rec
        .fields
        .iter()
        .map(|f| format!("{}: {}", swift_ident(&f.name), swift_type(&f.ty)))
        .collect();
    let _ = writeln!(out, "    public init({}) {{", init_params.join(", "));
    for f in &rec.fields {
        let fname = swift_ident(&f.name);
        let _ = writeln!(out, "        self.{fname} = {fname}");
    }
    out.push_str("    }\n");
    out.push_str("}\n");
}

pub(crate) fn emit_enum_decl(out: &mut String, en: &EnumDecl) {
    let type_name = swift_type_ident(&en.name);
    let _ = writeln!(out, "public enum {type_name}: Equatable {{");
    for v in &en.variants {
        let vname = swift_ident(&v.name);
        match &v.payload {
            Some(ty) => {
                let _ = writeln!(out, "    case {vname}({})", swift_type(ty));
            }
            None => {
                let _ = writeln!(out, "    case {vname}");
            }
        }
    }
    out.push_str("}\n");
}

pub(crate) fn emit_pure_fn(
    out: &mut String,
    f: &FnDecl,
    ctx: &EmitCtx<'_>,
    modifiers: &str,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let fn_name = swift_ident(&f.name);
    let mut env: HashMap<&str, ValueType> = HashMap::new();
    let mut params_swift = Vec::with_capacity(f.params.len());
    for p in &f.params {
        env.insert(p.name.as_str(), p.ty.clone());
        params_swift.push(format!("_ {}: {}", swift_ident(&p.name), swift_type(&p.ty)));
    }
    let ret = swift_type(&f.ret_ty);
    let _ = writeln!(
        out,
        "{pad}{modifiers}func {fn_name}({}) -> {ret} {{",
        params_swift.join(", ")
    );
    let body_code = emit_expr_coerced(&f.body, &env, Some(&f.ret_ty), ctx)?.render();
    let _ = writeln!(out, "{pad}    return {body_code}");
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

pub(crate) fn emit_tokens_file(app: &App) -> String {
    let mut out = String::new();
    out.push_str("import SwiftUI\n");
    out.push_str("#if canImport(UIKit)\n");
    out.push_str("import UIKit\n");
    out.push_str("#elseif canImport(AppKit)\n");
    out.push_str("import AppKit\n");
    out.push_str("#endif\n\n");
    out.push_str("public enum RefinelTokens {\n");
    out.push_str("    public static func dynamicColor(light: String, dark: String) -> Color {\n");
    out.push_str("        #if canImport(UIKit)\n");
    out.push_str("        return Color(UIColor { traits in\n");
    out.push_str("            let hex = traits.userInterfaceStyle == .dark ? dark : light\n");
    out.push_str("            let rgba = parseHexRGBA(hex)\n");
    out.push_str("            return UIColor(red: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))\n");
    out.push_str("        })\n");
    out.push_str("        #elseif canImport(AppKit)\n");
    out.push_str("        return Color(NSColor(name: nil) { appearance in\n");
    out.push_str(
        "            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua\n",
    );
    out.push_str("            let hex = isDark ? dark : light\n");
    out.push_str("            let rgba = parseHexRGBA(hex)\n");
    out.push_str("            return NSColor(srgbRed: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))\n");
    out.push_str("        })\n");
    out.push_str("        #else\n");
    out.push_str("        let rgba = parseHexRGBA(light)\n");
    out.push_str(
        "        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)\n",
    );
    out.push_str("        #endif\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func hexColor(_ hex: String) -> Color {\n");
    out.push_str("        let rgba = parseHexRGBA(hex)\n");
    out.push_str(
        "        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)\n",
    );
    out.push_str("    }\n\n");
    out.push_str("    private static func parseHexRGBA(_ hex: String) -> (r: Double, g: Double, b: Double, a: Double) {\n");
    out.push_str(
        "        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: \"#\"))\n",
    );
    out.push_str("        var value: UInt64 = 0\n");
    out.push_str("        Scanner(string: cleaned).scanHexInt64(&value)\n");
    out.push_str("        if cleaned.count == 8 {\n");
    out.push_str("            return (\n");
    out.push_str("                r: Double((value >> 24) & 0xFF) / 255.0,\n");
    out.push_str("                g: Double((value >> 16) & 0xFF) / 255.0,\n");
    out.push_str("                b: Double((value >> 8) & 0xFF) / 255.0,\n");
    out.push_str("                a: Double(value & 0xFF) / 255.0\n");
    out.push_str("            )\n");
    out.push_str("        }\n");
    out.push_str("        return (\n");
    out.push_str("            r: Double((value >> 16) & 0xFF) / 255.0,\n");
    out.push_str("            g: Double((value >> 8) & 0xFF) / 255.0,\n");
    out.push_str("            b: Double(value & 0xFF) / 255.0,\n");
    out.push_str("            a: 1.0\n");
    out.push_str("        )\n");
    out.push_str("    }\n");

    if !app.tokens.colors.is_empty() {
        out.push('\n');
        for color in &app.tokens.colors {
            let ident = token_ident(TokenCategory::Color, &color.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: Color = dynamicColor(light: {}, dark: {})",
                swift_string_literal(&color.light),
                swift_string_literal(&color.dark)
            );
        }
    }

    if !app.tokens.spaces.is_empty() {
        out.push('\n');
        for space in &app.tokens.spaces {
            let ident = token_ident(TokenCategory::Space, &space.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: CGFloat = {}",
                format_number(space.value)
            );
        }
    }

    if !app.tokens.radii.is_empty() {
        out.push('\n');
        for radius in &app.tokens.radii {
            let ident = token_ident(TokenCategory::Radius, &radius.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: CGFloat = {}",
                format_number(radius.value)
            );
        }
    }

    out.push_str("}\n");
    out
}

pub(crate) fn emit_capabilities_file(app: &App) -> Result<(String, Vec<String>), CompileError> {
    let mut seen = HashSet::new();
    let mut ordered_caps = Vec::new();
    for cap in &app.capabilities {
        if !capability_supported_on(&cap.name, TargetId::SwiftUi) {
            return Err(CompileError::Internal(format!(
                "capability '{}' is not supported on target 'swiftui'",
                cap.name
            )));
        }
        if seen.insert(cap.name.as_str()) {
            ordered_caps.push(cap.name.as_str());
        }
    }

    let needs_ui_appkit = ordered_caps
        .iter()
        .any(|c| matches!(*c, "clipboard/copy" | "haptics/impact" | "url/open"));
    let needs_local_auth = ordered_caps.contains(&"biometrics/authenticate");
    let mut has_http_get = false;
    let mut has_http_post = false;
    let mut has_http_post_json = false;
    let mut has_http_put_json = false;
    let mut has_http_patch_json = false;
    let mut has_http_delete = false;
    let mut has_storage_get = false;
    let mut has_storage_set = false;
    let mut has_storage_remove = false;
    let mut has_url_open = false;
    let mut has_device_uuid = false;
    let mut has_clock_now_ms = false;

    let mut permissions = Vec::new();
    let mut out = String::new();

    out.push_str("import Foundation\n");
    if needs_ui_appkit {
        out.push_str("#if canImport(UIKit)\n");
        out.push_str("import UIKit\n");
        out.push_str("#elseif canImport(AppKit)\n");
        out.push_str("import AppKit\n");
        out.push_str("#endif\n");
    }
    if needs_local_auth {
        out.push_str("#if canImport(LocalAuthentication)\n");
        out.push_str("import LocalAuthentication\n");
        out.push_str("#endif\n");
    }

    for cap_name in ordered_caps {
        match cap_name {
            "clipboard/copy" => {
                permissions.push("clipboard/copy".to_string());
                out.push('\n');
                out.push_str("public enum RefinelClipboard {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    public static func copy(_ text: String) async {\n");
                out.push_str("        #if canImport(UIKit)\n");
                out.push_str("        UIPasteboard.general.string = text\n");
                out.push_str("        #elseif canImport(AppKit)\n");
                out.push_str("        let pasteboard = NSPasteboard.general\n");
                out.push_str("        pasteboard.clearContents()\n");
                out.push_str("        pasteboard.setString(text, forType: .string)\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "haptics/impact" => {
                permissions.push("haptics/impact".to_string());
                out.push('\n');
                out.push_str("public enum RefinelHaptics {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    public static func impact(_ style: String) {\n");
                out.push_str("        #if canImport(UIKit)\n");
                out.push_str(
                    "        let feedbackStyle: UIImpactFeedbackGenerator.FeedbackStyle\n",
                );
                out.push_str("        switch style {\n");
                out.push_str("        case \"light\": feedbackStyle = .light\n");
                out.push_str("        case \"heavy\": feedbackStyle = .heavy\n");
                out.push_str("        case \"soft\": feedbackStyle = .soft\n");
                out.push_str("        case \"rigid\": feedbackStyle = .rigid\n");
                out.push_str("        default: feedbackStyle = .medium\n");
                out.push_str("        }\n");
                out.push_str(
                    "        let generator = UIImpactFeedbackGenerator(style: feedbackStyle)\n",
                );
                out.push_str("        generator.prepare()\n");
                out.push_str("        generator.impactOccurred()\n");
                out.push_str("        #elseif canImport(AppKit)\n");
                out.push_str("        NSHapticFeedbackManager.defaultPerformer.perform(.generic, performanceTime: .default)\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "biometrics/authenticate" => {
                permissions.push("biometrics/authenticate".to_string());
                out.push('\n');
                out.push_str("public enum RefinelBiometrics {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    @discardableResult\n");
                out.push_str(
                    "    public static func authenticate(_ reason: String) async -> Bool {\n",
                );
                out.push_str("        #if canImport(LocalAuthentication)\n");
                out.push_str("        let context = LAContext()\n");
                out.push_str("        var error: NSError?\n");
                out.push_str("        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {\n");
                out.push_str("            return false\n");
                out.push_str("        }\n");
                out.push_str("        do {\n");
                out.push_str("            return try await context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)\n");
                out.push_str("        } catch {\n");
                out.push_str("            return false\n");
                out.push_str("        }\n");
                out.push_str("        #else\n");
                out.push_str("        return false\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "http/get" => {
                permissions.push("http/get".to_string());
                has_http_get = true;
            }
            "http/post" => {
                permissions.push("http/post".to_string());
                has_http_post = true;
            }
            "http/post-json" => {
                permissions.push("http/post-json".to_string());
                has_http_post_json = true;
            }
            "http/put-json" => {
                permissions.push("http/put-json".to_string());
                has_http_put_json = true;
            }
            "http/patch-json" => {
                permissions.push("http/patch-json".to_string());
                has_http_patch_json = true;
            }
            "http/delete" => {
                permissions.push("http/delete".to_string());
                has_http_delete = true;
            }
            "storage/get" => {
                permissions.push("storage/get".to_string());
                has_storage_get = true;
            }
            "storage/set" => {
                permissions.push("storage/set".to_string());
                has_storage_set = true;
            }
            "storage/remove" => {
                permissions.push("storage/remove".to_string());
                has_storage_remove = true;
            }
            "url/open" => {
                permissions.push("url/open".to_string());
                has_url_open = true;
            }
            "device/uuid" => {
                permissions.push("device/uuid".to_string());
                has_device_uuid = true;
            }
            "clock/now-ms" => {
                permissions.push("clock/now-ms".to_string());
                has_clock_now_ms = true;
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' on target 'swiftui'"
                )));
            }
        }
    }

    if has_http_get
        || has_http_post
        || has_http_post_json
        || has_http_put_json
        || has_http_patch_json
        || has_http_delete
    {
        out.push('\n');
        out.push_str("public enum RefinelHttp {\n");
        out.push_str("    private static func parseURL(_ text: String) -> URL? {\n");
        out.push_str("        guard let url = URL(string: text),\n");
        out.push_str("              let scheme = url.scheme?.lowercased(),\n");
        out.push_str("              scheme == \"http\" || scheme == \"https\",\n");
        out.push_str("              let host = url.host,\n");
        out.push_str("              !host.isEmpty else {\n");
        out.push_str("            return nil\n");
        out.push_str("        }\n");
        out.push_str("        return url\n");
        out.push_str("    }\n\n");
        out.push_str("    private static func applyHeaders(_ headers: [HttpHeader], to request: inout URLRequest) {\n");
        out.push_str("        for header in headers {\n");
        out.push_str(
            "            request.setValue(header.value, forHTTPHeaderField: header.name)\n",
        );
        out.push_str("        }\n");
        out.push_str("    }\n\n");
        out.push_str(
            "    private static func send(_ request: URLRequest) async -> RefinelResult<HttpResponse, HttpError> {\n",
        );
        out.push_str("        do {\n");
        out.push_str(
            "            let (data, response) = try await URLSession.shared.data(for: request)\n",
        );
        out.push_str("            guard let http = response as? HTTPURLResponse else {\n");
        out.push_str(
            "                return .err(.requestFailed(\"HTTP response was unavailable\"))\n",
        );
        out.push_str("            }\n");
        out.push_str("            var headers: [HttpHeader] = []\n");
        out.push_str("            for (name, value) in http.allHeaderFields {\n");
        out.push_str("                headers.append(HttpHeader(name: String(describing: name), value: String(describing: value)))\n");
        out.push_str("            }\n");
        out.push_str("            return .ok(HttpResponse(status: http.statusCode, headers: headers, body: String(decoding: data, as: UTF8.self)))\n");
        out.push_str("        } catch {\n");
        out.push_str("            return .err(.requestFailed(error.localizedDescription))\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
        if has_http_get {
            out.push('\n');
            out.push_str("    public static func get(_ urlText: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"GET\"\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_post {
            out.push('\n');
            out.push_str("    public static func post(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"POST\"\n");
            out.push_str("        request.setValue(\"text/plain; charset=utf-8\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_post_json {
            out.push('\n');
            out.push_str("    public static func postJson(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"POST\"\n");
            out.push_str("        request.setValue(\"application/json\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_put_json {
            out.push('\n');
            out.push_str("    public static func putJson(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"PUT\"\n");
            out.push_str("        request.setValue(\"application/json\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_patch_json {
            out.push('\n');
            out.push_str("    public static func patchJson(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"PATCH\"\n");
            out.push_str("        request.setValue(\"application/json\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_delete {
            out.push('\n');
            out.push_str("    public static func delete(_ urlText: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"DELETE\"\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        out.push_str("}\n");
    }

    if has_storage_get || has_storage_set || has_storage_remove {
        out.push('\n');
        out.push_str("public enum RefinelStorage {\n");
        out.push_str("    private static let keyPrefix = \"refinel.storage.\"\n");
        if has_storage_get {
            out.push('\n');
            out.push_str("    @MainActor\n");
            out.push_str("    public static func get(_ key: String) async -> Optional<String> {\n");
            out.push_str("        UserDefaults.standard.string(forKey: keyPrefix + key)\n");
            out.push_str("    }\n");
        }
        if has_storage_set {
            out.push('\n');
            out.push_str("    @MainActor\n");
            out.push_str("    public static func set(_ key: String, _ value: String) async {\n");
            out.push_str("        UserDefaults.standard.set(value, forKey: keyPrefix + key)\n");
            out.push_str("    }\n");
        }
        if has_storage_remove {
            out.push('\n');
            out.push_str("    @MainActor\n");
            out.push_str("    public static func remove(_ key: String) async {\n");
            out.push_str("        UserDefaults.standard.removeObject(forKey: keyPrefix + key)\n");
            out.push_str("    }\n");
        }
        out.push_str("}\n");
    }

    if has_url_open {
        out.push('\n');
        out.push_str("public enum RefinelUrl {\n");
        out.push_str("    @MainActor\n");
        out.push_str("    @discardableResult\n");
        out.push_str("    public static func open(_ urlText: String) async -> Bool {\n");
        out.push_str("        guard let url = RefinelExternalURL.validated(urlText) else {\n");
        out.push_str("            return false\n");
        out.push_str("        }\n");
        out.push_str("        #if os(macOS)\n");
        out.push_str("        return NSWorkspace.shared.open(url)\n");
        out.push_str("        #elseif canImport(UIKit)\n");
        out.push_str("        return await UIApplication.shared.open(url)\n");
        out.push_str("        #else\n");
        out.push_str("        return false\n");
        out.push_str("        #endif\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_device_uuid {
        out.push('\n');
        out.push_str("public enum RefinelDevice {\n");
        out.push_str("    public static func uuid() async -> String {\n");
        out.push_str("        UUID().uuidString.lowercased()\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_clock_now_ms {
        out.push('\n');
        out.push_str("public enum RefinelClock {\n");
        out.push_str("    public static func nowMs() async -> Double {\n");
        out.push_str("        (Date().timeIntervalSince1970 * 1000.0).rounded(.towardZero)\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    Ok((out, permissions))
}

pub(crate) fn app_uses_store(app: &App) -> bool {
    !app.states.is_empty()
        || !app.derived.is_empty()
        || !app.actions.is_empty()
        || app.screens.len() > 1
        || app
            .screens
            .iter()
            .any(|s| s.actions.iter().any(|a| a.body.contains_navigation()))
}

pub(crate) fn swift_action_call_target(app: &App, screen: Option<&Screen>, name: &str) -> String {
    let method = swift_ident(name);
    match app.resolve_action(screen, name) {
        Some((refinel_core::ast::ActionScope::App, _)) => format!("refinelStore.{method}"),
        _ => method,
    }
}

pub(crate) fn route_case_name(screen_name: &str) -> String {
    swift_ident(screen_name)
}

pub(crate) fn emit_app_store_file(app: &App) -> Result<String, CompileError> {
    let pure_ctx = EmitCtx {
        app,
        screen: None,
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
    out.push_str("import SwiftUI\nimport Combine\n\n");

    out.push_str("public enum RefinelRoute {\n");
    for screen in &app.screens {
        let case_name = route_case_name(&screen.name);
        if screen.params.is_empty() {
            let _ = writeln!(out, "    case {case_name}");
        } else {
            let fields: Vec<String> = screen
                .params
                .iter()
                .map(|p| format!("{}: {}", swift_ident(&p.name), swift_type(&p.ty)))
                .collect();
            let _ = writeln!(out, "    case {case_name}({})", fields.join(", "));
        }
    }
    out.push_str("}\n\n");

    out.push_str("public struct RefinelStackEntry: Identifiable {\n");
    out.push_str("    public let id: UUID\n");
    out.push_str("    public let route: RefinelRoute\n\n");
    out.push_str("    public init(route: RefinelRoute) {\n");
    out.push_str("        self.id = UUID()\n");
    out.push_str("        self.route = route\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    let initial_case = route_case_name(&app.screens[0].name);
    out.push_str("@MainActor\n");
    out.push_str("public final class RefinelAppStore: ObservableObject {\n");
    out.push_str("    @Published public var routeStack: [RefinelStackEntry]\n");
    for st in &app.states {
        let ident = swift_ident(&st.name);
        let ty = swift_type(&st.ty);
        let _ = writeln!(out, "    @Published public var {ident}: {ty}");
    }
    out.push_str("\n    public init() {\n");
    let _ = writeln!(
        out,
        "        self.routeStack = [RefinelStackEntry(route: .{initial_case})]"
    );
    for st in &app.states {
        let ident = swift_ident(&st.name);
        let init_code =
            emit_expr_coerced(&st.init, &HashMap::new(), Some(&st.ty), &pure_ctx)?.render();
        let _ = writeln!(out, "        self.{ident} = {init_code}");
    }
    out.push_str("    }\n\n");
    out.push_str("    public var canGoBack: Bool {\n");
    out.push_str("        routeStack.count > 1\n");
    out.push_str("    }\n\n");
    out.push_str("    public func navigate(_ route: RefinelRoute) {\n");
    out.push_str("        routeStack.append(RefinelStackEntry(route: route))\n");
    out.push_str("    }\n\n");
    out.push_str("    public func replace(_ route: RefinelRoute) {\n");
    out.push_str("        let entry = RefinelStackEntry(route: route)\n");
    out.push_str("        if routeStack.isEmpty {\n");
    out.push_str("            routeStack = [entry]\n");
    out.push_str("        } else {\n");
    out.push_str("            routeStack[routeStack.count - 1] = entry\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    public func back() {\n");
    out.push_str("        if routeStack.count > 1 {\n");
    out.push_str("            routeStack.removeLast()\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    let mut store_types: HashMap<&str, ValueType> = app
        .states
        .iter()
        .map(|st| (st.name.as_str(), st.ty.clone()))
        .collect();
    for d in &app.derived {
        store_types.insert(d.name.as_str(), d.ty.clone());
    }
    if !app.derived.is_empty() {
        let order = topo_sort_deriveds(&app.derived).map_err(|cycle| {
            CompileError::Internal(format!("cyclic app derived state: {}", cycle.join(" -> ")))
        })?;
        for idx in order {
            let d = &app.derived[idx];
            let ident = swift_ident(&d.name);
            let ty = swift_type(&d.ty);
            let expr_code =
                emit_expr_coerced(&d.expr, &store_types, Some(&d.ty), &pure_ctx)?.render();
            out.push('\n');
            let _ = writeln!(out, "    public var {ident}: {ty} {{");
            let _ = writeln!(out, "        {expr_code}");
            out.push_str("    }\n");
        }
    }
    if !app.actions.is_empty() {
        let action_ctx = EmitCtx {
            app,
            screen: None,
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
        for action in &app.actions {
            out.push('\n');
            emit_action_method_with_visibility(
                &mut out,
                action,
                &store_types,
                &action_ctx,
                "public",
            )?;
        }
    }
    out.push_str("}\n");

    Ok(out)
}

pub(crate) fn screen_has_lifecycle_hooks(screen: &Screen) -> bool {
    !screen.on_appear.is_empty() || !screen.on_disappear.is_empty()
}

pub(crate) fn emit_app_entry_file(
    app: &App,
    app_type_name: &str,
    first_screen_view: &str,
    use_app_store: bool,
) -> Result<String, CompileError> {
    if !use_app_store {
        return Ok(format!(
            "import SwiftUI\n\n@main\nstruct {app_type_name}: App {{\n    var body: some Scene {{\n        WindowGroup {{\n            {first_screen_view}()\n        }}\n    }}\n}}\n"
        ));
    }

    let any_lifecycle = app.screens.iter().any(screen_has_lifecycle_hooks);
    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    out.push_str("public struct RefinelRootView: View {\n");
    out.push_str("    @StateObject private var store = RefinelAppStore()\n\n");
    out.push_str("    public init() {}\n\n");
    out.push_str("    public var body: some View {\n");
    out.push_str("        ZStack {\n");
    out.push_str("            ForEach(Array(store.routeStack.enumerated()), id: \\.element.id) { index, entry in\n");
    out.push_str("                let isTop = index == store.routeStack.count - 1\n");
    if any_lifecycle {
        out.push_str("                routeView(for: entry.route, isActive: isTop)\n");
    } else {
        out.push_str("                routeView(for: entry.route)\n");
    }
    out.push_str("                    .opacity(isTop ? 1 : 0)\n");
    out.push_str("                    .allowsHitTesting(isTop)\n");
    out.push_str("                    .accessibilityHidden(!isTop)\n");
    out.push_str("            }\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    @ViewBuilder\n");
    if any_lifecycle {
        out.push_str(
            "    private func routeView(for route: RefinelRoute, isActive: Bool) -> some View {\n",
        );
    } else {
        out.push_str("    private func routeView(for route: RefinelRoute) -> some View {\n");
    }
    out.push_str("        switch route {\n");
    for screen in &app.screens {
        let case_name = route_case_name(&screen.name);
        let view_name = screen_view_name(&screen.name)?;
        let active_arg = if screen_has_lifecycle_hooks(screen) {
            Some("isActive: isActive")
        } else {
            None
        };
        if screen.params.is_empty() {
            let _ = writeln!(out, "        case .{case_name}:");
            if let Some(active_arg) = active_arg {
                let _ = writeln!(out, "            {view_name}(store: store, {active_arg})");
            } else {
                let _ = writeln!(out, "            {view_name}(store: store)");
            }
        } else {
            let bindings: Vec<String> = screen
                .params
                .iter()
                .map(|p| format!("let {}", swift_ident(&p.name)))
                .collect();
            let mut args: Vec<String> = screen
                .params
                .iter()
                .map(|p| {
                    let ident = swift_ident(&p.name);
                    format!("{ident}: {ident}")
                })
                .collect();
            if let Some(active_arg) = active_arg {
                args.push(active_arg.to_string());
            }
            let _ = writeln!(out, "        case .{case_name}({}):", bindings.join(", "));
            let _ = writeln!(
                out,
                "            {view_name}(store: store, {})",
                args.join(", ")
            );
        }
    }
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("@main\n");
    let _ = writeln!(out, "struct {app_type_name}: App {{");
    out.push_str("    var body: some Scene {\n");
    out.push_str("        WindowGroup {\n");
    out.push_str("            RefinelRootView()\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    Ok(out)
}
