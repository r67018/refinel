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

const REFINEL_RUNTIME_SWIFT: &str = r#"public enum RefinelRuntime {
    private static func scalarCompare(_ a: String, _ b: String) -> Int {
        let ac = Array(a.unicodeScalars)
        let bc = Array(b.unicodeScalars)
        let n = Swift.min(ac.count, bc.count)
        for i in 0..<n {
            let av = ac[i].value
            let bv = bc[i].value
            if av != bv { return av < bv ? -1 : 1 }
        }
        if ac.count < bc.count { return -1 }
        if ac.count > bc.count { return 1 }
        return 0
    }

    private static func scalarsToString(_ scalars: ArraySlice<Unicode.Scalar>) -> String {
        String(String.UnicodeScalarView(scalars))
    }

    public static func intAdd(_ a: Int, _ b: Int) -> Int { a &+ b }
    public static func intSub(_ a: Int, _ b: Int) -> Int { a &- b }
    public static func intMul(_ a: Int, _ b: Int) -> Int { a &* b }
    public static func intDiv(_ a: Int, _ b: Int) -> Int {
        if b == 0 { return 0 }
        if a == Int.min && b == -1 { return Int.min }
        return a / b
    }
    public static func intMod(_ a: Int, _ b: Int) -> Int {
        if b == 0 { return 0 }
        if a == Int.min && b == -1 { return 0 }
        return a % b
    }
    public static func intNeg(_ a: Int) -> Int { 0 &- a }
    public static func intAbs(_ a: Int) -> Int { a == Int.min ? Int.min : Swift.abs(a) }
    public static func intMin(_ a: Int, _ b: Int) -> Int { Swift.min(a, b) }
    public static func intMax(_ a: Int, _ b: Int) -> Int { Swift.max(a, b) }

    public static func floatAdd(_ a: Double, _ b: Double) -> Double { a + b }
    public static func floatSub(_ a: Double, _ b: Double) -> Double { a - b }
    public static func floatMul(_ a: Double, _ b: Double) -> Double { a * b }
    public static func floatDiv(_ a: Double, _ b: Double) -> Double {
        if b == 0.0 { return 0.0 }
        let r = a / b
        return r.isFinite ? r : 0.0
    }
    public static func floatNeg(_ a: Double) -> Double { -a }
    public static func floatAbs(_ a: Double) -> Double { Swift.abs(a) }
    public static func floatMin(_ a: Double, _ b: Double) -> Double {
        if a.isNaN { return b }
        if b.isNaN { return a }
        return Swift.min(a, b)
    }
    public static func floatMax(_ a: Double, _ b: Double) -> Double {
        if a.isNaN { return b }
        if b.isNaN { return a }
        return Swift.max(a, b)
    }

    public static func intToFloat(_ a: Int) -> Double { Double(a) }
    public static func floatToInt(_ x: Double) -> Int {
        if x.isNaN { return 0 }
        if x >= Double(Int.max) { return Int.max }
        if x <= Double(Int.min) { return Int.min }
        return Int(x)
    }
    public static func intToText(_ a: Int) -> String { String(a) }
    public static func floatToText(_ x: Double) -> String {
        if !x.isFinite || x == 0.0 { return "0" }
        if x.rounded(.towardZero) == x && Swift.abs(x) < 9_223_372_036_854_775_000.0 {
            return String(Int64(x))
        }
        var s = String(format: "%.4f", locale: Locale(identifier: "en_US_POSIX"), x)
        while s.contains(".") && s.hasSuffix("0") { s.removeLast() }
        if s.hasSuffix(".") { s.removeLast() }
        if s == "-0" { return "0" }
        return s
    }
    public static func boolToText(_ b: Bool) -> String { b ? "true" : "false" }
    public static func strConcat(_ parts: [String]) -> String { parts.joined() }
    public static func boolNot(_ b: Bool) -> Bool { !b }

    public static func intEq(_ a: Int, _ b: Int) -> Bool { a == b }
    public static func intNeq(_ a: Int, _ b: Int) -> Bool { a != b }
    public static func intLt(_ a: Int, _ b: Int) -> Bool { a < b }
    public static func intLte(_ a: Int, _ b: Int) -> Bool { a <= b }
    public static func intGt(_ a: Int, _ b: Int) -> Bool { a > b }
    public static func intGte(_ a: Int, _ b: Int) -> Bool { a >= b }
    public static func floatEq(_ a: Double, _ b: Double) -> Bool { a == b }
    public static func floatNeq(_ a: Double, _ b: Double) -> Bool { a != b }
    public static func floatLt(_ a: Double, _ b: Double) -> Bool { a < b }
    public static func floatLte(_ a: Double, _ b: Double) -> Bool { a <= b }
    public static func floatGt(_ a: Double, _ b: Double) -> Bool { a > b }
    public static func floatGte(_ a: Double, _ b: Double) -> Bool { a >= b }
    public static func boolEq(_ a: Bool, _ b: Bool) -> Bool { a == b }
    public static func boolNeq(_ a: Bool, _ b: Bool) -> Bool { a != b }
    public static func strEq(_ a: String, _ b: String) -> Bool {
        a.unicodeScalars.elementsEqual(b.unicodeScalars)
    }
    public static func strEq(_ a: String?, _ b: String) -> Bool {
        guard let a = a else { return false }
        return strEq(a, b)
    }
    public static func strNeq(_ a: String, _ b: String) -> Bool { !strEq(a, b) }
    public static func strLt(_ a: String, _ b: String) -> Bool { scalarCompare(a, b) < 0 }
    public static func strLte(_ a: String, _ b: String) -> Bool { scalarCompare(a, b) <= 0 }
    public static func strGt(_ a: String, _ b: String) -> Bool { scalarCompare(a, b) > 0 }
    public static func strGte(_ a: String, _ b: String) -> Bool { scalarCompare(a, b) >= 0 }
    public static func eq<T: Equatable>(_ a: T, _ b: T) -> Bool { a == b }
    public static func neq<T: Equatable>(_ a: T, _ b: T) -> Bool { a != b }

    public static func strTrim(_ s: String) -> String {
        s.trimmingCharacters(in: .whitespacesAndNewlines)
    }
    public static func strLower(_ s: String) -> String { s.lowercased() }
    public static func strUpper(_ s: String) -> String { s.uppercased() }
    public static func strStartsWith(_ s: String, _ p: String) -> Bool {
        let hs = Array(s.unicodeScalars)
        let ps = Array(p.unicodeScalars)
        if ps.count > hs.count { return false }
        return Array(hs[0..<ps.count]) == ps
    }
    public static func strEndsWith(_ s: String, _ p: String) -> Bool {
        let hs = Array(s.unicodeScalars)
        let ps = Array(p.unicodeScalars)
        if ps.count > hs.count { return false }
        return Array(hs[(hs.count - ps.count)..<hs.count]) == ps
    }
    public static func strContains(_ s: String, _ sub: String) -> Bool {
        if sub.isEmpty { return true }
        let hay = Array(s.unicodeScalars)
        let pat = Array(sub.unicodeScalars)
        if pat.count > hay.count { return false }
        let limit = hay.count - pat.count
        for i in 0...limit {
            if Array(hay[i..<(i + pat.count)]) == pat { return true }
        }
        return false
    }
    public static func strReplace(_ s: String, _ from: String, _ to: String) -> String {
        let hay = Array(s.unicodeScalars)
        let pat = Array(from.unicodeScalars)
        let rep = Array(to.unicodeScalars)
        var out = String.UnicodeScalarView()
        if pat.isEmpty {
            out.append(contentsOf: rep)
            for sc in hay {
                out.append(sc)
                out.append(contentsOf: rep)
            }
            return String(out)
        }
        var i = 0
        while i < hay.count {
            if i + pat.count <= hay.count && Array(hay[i..<(i + pat.count)]) == pat {
                out.append(contentsOf: rep)
                i += pat.count
            } else {
                out.append(hay[i])
                i += 1
            }
        }
        return String(out)
    }
    public static func strLen(_ s: String) -> Int { s.unicodeScalars.count }
    public static func strIsEmpty(_ s: String) -> Bool { s.isEmpty }

    public static func parseInt(_ raw: String) -> RefinelResult<Int, String> {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if let v = Int(trimmed) { return .ok(v) }
        return .err("invalid integer: \(trimmed)")
    }
    public static func parseFloat(_ raw: String) -> RefinelResult<Double, String> {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if let v = Double(trimmed), v.isFinite { return .ok(v) }
        return .err("invalid float: \(trimmed)")
    }

    public static func substring(_ s: String, _ start: Int, _ end: Int) -> String {
        let scalars = Array(s.unicodeScalars)
        let n = scalars.count
        let lo = Swift.min(Swift.max(start, 0), n)
        let hi = Swift.min(Swift.max(end, lo), n)
        if lo == hi { return "" }
        return String(String.UnicodeScalarView(scalars[lo..<hi]))
    }
    public static func indexOf(_ s: String, _ needle: String) -> Int {
        if needle.isEmpty { return 0 }
        let hay = Array(s.unicodeScalars)
        let pat = Array(needle.unicodeScalars)
        if pat.count > hay.count { return -1 }
        let limit = hay.count - pat.count
        for i in 0...limit {
            if Array(hay[i..<(i + pat.count)]) == pat { return i }
        }
        return -1
    }
    public static func split(_ s: String, _ sep: String) -> [String] {
        let hay = Array(s.unicodeScalars)
        if sep.isEmpty {
            var out = [""]
            for sc in hay { out.append(String(sc)) }
            out.append("")
            return out
        }
        let pat = Array(sep.unicodeScalars)
        var out: [String] = []
        var i = 0
        var start = 0
        while i < hay.count {
            if i + pat.count <= hay.count && Array(hay[i..<(i + pat.count)]) == pat {
                out.append(scalarsToString(hay[start..<i]))
                i += pat.count
                start = i
            } else {
                i += 1
            }
        }
        out.append(scalarsToString(hay[start..<hay.count]))
        return out
    }
    public static func join(_ xs: [String], _ sep: String) -> String {
        xs.joined(separator: sep)
    }

    public static func listLen<T>(_ xs: [T]) -> Int { xs.count }
    public static func listIsEmpty<T>(_ xs: [T]) -> Bool { xs.isEmpty }
    public static func first<T>(_ xs: [T]) -> T? { xs.first }
    public static func last<T>(_ xs: [T]) -> T? { xs.last }
    public static func nth<T>(_ items: [T], _ index: Int) -> T? {
        guard index >= 0 && index < items.count else { return nil }
        return items[index]
    }
    public static func append<T>(_ items: [T], _ item: T) -> [T] {
        var copy = items
        copy.append(item)
        return copy
    }
    public static func listConcat<T>(_ a: [T], _ b: [T]) -> [T] { a + b }
    public static func reverse<T>(_ items: [T]) -> [T] { Array(items.reversed()) }
    public static func take<T>(_ items: [T], _ count: Int) -> [T] {
        Array(items.prefix(Swift.max(0, count)))
    }
    public static func drop<T>(_ items: [T], _ count: Int) -> [T] {
        Array(items.dropFirst(Swift.max(0, count)))
    }
    public static func listContains<T: Equatable>(_ xs: [T], _ item: T) -> Bool {
        xs.contains(item)
    }
    public static func listContainsStr(_ xs: [String], _ item: String) -> Bool {
        xs.contains { strEq($0, item) }
    }
    public static func mapList<T, U>(_ xs: [T], _ f: (T) -> U) -> [U] { xs.map(f) }
    public static func filterList<T>(_ xs: [T], _ f: (T) -> Bool) -> [T] { xs.filter(f) }
    public static func foldList<T, A>(_ xs: [T], _ initial: A, _ f: (A, T) -> A) -> A {
        xs.reduce(initial, f)
    }
    public static func find<T>(_ xs: [T], _ f: (T) -> Bool) -> T? { xs.first(where: f) }
    public static func any<T>(_ xs: [T], _ f: (T) -> Bool) -> Bool { xs.contains(where: f) }
    public static func all<T>(_ xs: [T], _ f: (T) -> Bool) -> Bool { xs.allSatisfy(f) }
    public static func sortBy<T, K: RefinelSortKey>(_ items: [T], _ keyFn: (T) -> K) -> [T] {
        let keyed = items.enumerated().map { (idx: $0.offset, item: $0.element, key: keyFn($0.element)) }
        return keyed.sorted { a, b in
            if K.refinelLessThan(a.key, b.key) { return true }
            if K.refinelLessThan(b.key, a.key) { return false }
            return a.idx < b.idx
        }.map { $0.item }
    }
    public static func sortByDesc<T, K: RefinelSortKey>(_ items: [T], _ keyFn: (T) -> K) -> [T] {
        let keyed = items.enumerated().map { (idx: $0.offset, item: $0.element, key: keyFn($0.element)) }
        return keyed.sorted { a, b in
            if K.refinelLessThan(b.key, a.key) { return true }
            if K.refinelLessThan(a.key, b.key) { return false }
            return a.idx < b.idx
        }.map { $0.item }
    }

    public static func isOk<T: Equatable, E: Equatable>(_ r: RefinelResult<T, E>) -> Bool { r.isOk }
    public static func isErr<T: Equatable, E: Equatable>(_ r: RefinelResult<T, E>) -> Bool { r.isErr }
    public static func isSome<T>(_ o: T?) -> Bool { o != nil }
    public static func isNone<T>(_ o: T?) -> Bool { o == nil }
    public static func resultUnwrapOr<T: Equatable, E: Equatable>(_ r: RefinelResult<T, E>, _ fallback: T) -> T {
        r.unwrapOr(fallback)
    }
    public static func optionUnwrapOr<T>(_ opt: T?, _ defaultValue: T) -> T { opt ?? defaultValue }
    public static func resultMapOk<T: Equatable, E: Equatable, U: Equatable>(_ r: RefinelResult<T, E>, _ f: (T) -> U) -> RefinelResult<U, E> {
        r.mapOk(f)
    }
    public static func resultMapErr<T: Equatable, E: Equatable, F: Equatable>(_ r: RefinelResult<T, E>, _ f: (E) -> F) -> RefinelResult<T, F> {
        r.mapErr(f)
    }
    public static func optionMap<T, U>(_ opt: T?, _ f: (T) -> U) -> U? { opt.map(f) }
    public static func optionAndThen<T, U>(_ opt: T?, _ f: (T) -> U?) -> U? { opt.flatMap(f) }
    public static func resultAndThen<T: Equatable, E: Equatable, U: Equatable>(_ r: RefinelResult<T, E>, _ f: (T) -> RefinelResult<U, E>) -> RefinelResult<U, E> {
        r.andThen(f)
    }

    public static func clamp<T: Comparable>(_ value: T, _ low: T, _ high: T) -> T {
        Swift.min(Swift.max(value, low), high)
    }
    public static func clampToInt32(_ x: Double) -> Int {
        if x.isNaN { return 0 }
        if x >= 2_147_483_647.0 { return 2_147_483_647 }
        if x <= -2_147_483_648.0 { return -2_147_483_648 }
        return Int(x)
    }
    public static func floor(_ x: Double) -> Int {
        clampToInt32(x.rounded(.down))
    }
    public static func ceil(_ x: Double) -> Int {
        clampToInt32(x.rounded(.up))
    }
    public static func round(_ x: Double) -> Int {
        if x.isNaN { return 0 }
        if !x.isFinite { return clampToInt32(x) }
        let t = x.rounded(.towardZero)
        let sign: Double = x < 0.0 ? -1.0 : (x > 0.0 ? 1.0 : 0.0)
        let r = Swift.abs(x - t) >= 0.5 ? t + sign : t
        return clampToInt32(r)
    }
    public static func sqrt(_ x: Double) -> Double {
        if !x.isFinite || x < 0.0 { return 0.0 }
        let r = x.squareRoot()
        return r.isFinite ? r : 0.0
    }
    public static func pow(_ base: Double, _ exp: Double) -> Double {
        let r = Foundation.pow(base, exp)
        return r.isFinite ? r : 0.0
    }
    public static func keyedItems<T, K: Hashable>(_ xs: [T], _ keyFn: (T) -> K) -> [RefinelKeyedItem<K, T>] {
        xs.map { RefinelKeyedItem(id: keyFn($0), value: $0) }
    }
    public static func indexedItems<T>(_ xs: [T]) -> [RefinelKeyedItem<Int, T>] {
        xs.enumerated().map { RefinelKeyedItem(id: $0.offset, value: $0.element) }
    }
}
"#;

pub(crate) fn emit_logic_file(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();
    out.push_str("import Foundation\nimport Combine\n\n");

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
    out.push_str("extension String: RefinelSortKey { public static func refinelLessThan(_ lhs: String, _ rhs: String) -> Bool { RefinelRuntime.strLt(lhs, rhs) } }\n");
    out.push_str("extension Bool: RefinelSortKey { public static func refinelLessThan(_ lhs: Bool, _ rhs: Bool) -> Bool { !lhs && rhs } }\n\n");

    // Pure runtime helpers
    out.push_str(REFINEL_RUNTIME_SWIFT);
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

    out.push_str("\n@MainActor\npublic final class RefinelTickClock: ObservableObject {\n");
    out.push_str("    public static let shared = RefinelTickClock()\n");
    out.push_str("    public let publisher = Timer.publish(every: 0.016, on: .main, in: .common).autoconnect()\n");
    out.push_str("    private init() {}\n");
    out.push_str("}\n");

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

pub(crate) fn screen_needs_active(screen: &Screen) -> bool {
    screen_has_lifecycle_hooks(screen) || !screen.ticks.is_empty()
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

    let any_lifecycle = app.screens.iter().any(screen_needs_active);
    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    out.push_str("public struct RefinelRootView: View {\n");
    out.push_str("    @StateObject private var store: RefinelAppStore\n\n");
    out.push_str("    public init() {\n");
    out.push_str("        _store = StateObject(wrappedValue: RefinelAppStore())\n");
    out.push_str("    }\n\n");
    out.push_str("    public init(store: RefinelAppStore) {\n");
    out.push_str("        _store = StateObject(wrappedValue: store)\n");
    out.push_str("    }\n\n");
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
        let active_arg = if screen_needs_active(screen) {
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
