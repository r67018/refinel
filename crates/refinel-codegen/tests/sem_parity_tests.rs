#[path = "support/compose_typecheck.rs"]
mod compose_typecheck;

use refinel_codegen::{compile_compose, compile_swiftui};
use refinel_core::{
    BUILTIN_PURE_FUNCTIONS, Runtime, RuntimeValue, TargetId, eval_pure_function, parse_app,
    verify_app_for_target,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;

const BUILTIN_CASES: &[&str] = &[
    // Formatting / wrapping / 64-bit int / division edge cases
    r#"(str 1.0)"#,
    r#"(str -0.0)"#,
    r#"(str (+ 0.1 0.2))"#,
    r#"(str (* 100000 100000))"#,
    r#"(str (+ 3000000000 7))"#,
    r#"(str (+ 9223372036854775807 1))"#,
    r#"(str (- -9223372036854775808 1))"#,
    r#"(str (abs -9223372036854775808))"#,
    r#"(str (- 0 -9223372036854775808))"#,
    r#"(str (/ 42 0))"#,
    r#"(str (mod 42 0))"#,
    r#"(str (/ 1.0 0.0))"#,
    r#"(str (/ -9223372036854775808 -1))"#,
    r#"(str (mod -9223372036854775808 -1))"#,
    r#"(str (clamp 5 10 0))"#,
    r#"(str (clamp 5.0 10.0 0.0))"#,
    // Unicode scalar equality, containment, length, ordering
    "(str (= \"\u{00e9}\" \"e\u{0301}\"))",
    "(str (contains? \"caf\u{00e9}\" \"e\u{0301}\"))",
    "(str (len \"e\u{0301}\"))",
    "(str (= \"\u{00e9}\" \"\u{00e9}\"))",
    r#"(str (len "😀a"))"#,
    r#"(str (substring "a😀b" 1 2))"#,
    r#"(str (index-of "a😀b" "b"))"#,
    "(str (< \"\u{e000}\" \"😀\"))",
    r#"(str (starts-with? "a😀b" "a😀"))"#,
    r#"(str (ends-with? "a😀b" "😀b"))"#,
    r#"(str (contains? "a😀b" "😀"))"#,
    // Empty pattern replace/split and emoji scalar handling
    r#"(str (replace "ab" "" "-"))"#,
    r#"(str (replace "😀" "" "-"))"#,
    r#"(str (replace "" "" "-"))"#,
    r#"(str (join (split "a😀" "") "|"))"#,
    r#"(str (replace "a😀b😀" "😀" "X"))"#,
    r#"(str (join (split "a😀b😀" "😀") "|"))"#,
    // parse-int / parse-float error messages and 64-bit parsing
    r#"(match (parse-int "  abc  ") (case (ok n) (str n)) (case (err e) e))"#,
    r#"(match (parse-float "  xyz  ") (case (ok v) (str v)) (case (err e) e))"#,
    r#"(str (unwrap-or (parse-int "3000000000") 0))"#,
    r#"(str (unwrap-or (parse-int " 42 ") 0))"#,
    r#"(str (unwrap-or (parse-float " 1.5 ") 0.0))"#,
    // Numeric conversion and math builtins
    r#"(str (to-int 3.9))"#,
    r#"(str (to-int -3.9))"#,
    r#"(str (to-int 100000000000000000000.0))"#,
    r#"(str (+ (to-float 3) 0.5))"#,
    r#"(str (floor 2.9))"#,
    r#"(str (ceil -2.1))"#,
    r#"(str (round 2.5))"#,
    r#"(str (sqrt 9))"#,
    r#"(str (pow 2 10))"#,
    r#"(str (abs -5))"#,
    r#"(str (abs -5.5))"#,
    r#"(str (min 3 2))"#,
    r#"(str (max 3 2))"#,
    r#"(str (min 3 2.5))"#,
    // String builtins
    "(str (trim \"  Hi \\n\"))",
    r#"(str (lower "AbC"))"#,
    r#"(str (upper "AbC"))"#,
    r#"(str (contains? ["a" "b"] "b"))"#,
    "(str (contains? [\"\u{00e9}\"] \"e\u{0301}\"))",
    // List structural builtins
    r#"(str (len [1 2 3]))"#,
    r#"(str (empty? ""))"#,
    r#"(str (empty? [1]))"#,
    r#"(str (empty? (filter [1] (fn [x :int] (> x 2)))))"#,
    r#"(match (first [10 20 30]) (case (some v) (str v)) (case none "none"))"#,
    r#"(match (last [10 20 30]) (case (some v) (str v)) (case none "none"))"#,
    r#"(match (nth [10 20 30] 1) (case (some v) (str v)) (case none "none"))"#,
    r#"(match (nth [10 20 30] 9) (case (some v) (str v)) (case none "none"))"#,
    r#"(str (join (append ["a" "b"] "c") ","))"#,
    r#"(str (join (concat ["a" "b"] ["c" "d"]) ","))"#,
    r#"(str (join (reverse ["a" "b" "c"]) ","))"#,
    r#"(str (join (take ["a" "b" "c"] 2) ","))"#,
    r#"(str (join (drop ["a" "b" "c"] 2) ","))"#,
    // Higher-order list builtins
    r#"(str (join (map [1 2 3] (fn [x :int] (str (* x 2)))) ","))"#,
    r#"(str (join (map (filter [1 2 3 4] (fn [x :int] (> x 2))) (fn [x :int] (str x))) ","))"#,
    r#"(str (fold [1 2 3] 0 (fn [acc :int x :int] (+ acc x))))"#,
    r#"(str (join (sort-by ["b" "a" "c"] (fn [x :string] x)) ","))"#,
    r#"(str (join (sort-by-desc ["b" "a" "c"] (fn [x :string] x)) ","))"#,
    "(str (join (sort-by [\"😀\" \"\u{e000}\" \"a\"] (fn [x :string] x)) \"|\"))",
    r#"(str (join (map (sort-by [3 1 2 1] (fn [x :int] x)) (fn [x :int] (str x))) ","))"#,
    r#"(str (join (map (sort-by-desc [3 1 2 1] (fn [x :int] x)) (fn [x :int] (str x))) ","))"#,
    r#"(match (find [1 2 3] (fn [x :int] (> x 1))) (case (some v) (str v)) (case none "none"))"#,
    r#"(match (find [1 2 3] (fn [x :int] (> x 9))) (case (some v) (str v)) (case none "none"))"#,
    r#"(str (any? [1 2 3] (fn [x :int] (= x 2))))"#,
    r#"(str (all? [1 2 3] (fn [x :int] (> x 0))))"#,
    // Option / Result builtins
    r#"(str (is-ok (parse-int "42")))"#,
    r#"(str (is-err (parse-int "bad")))"#,
    r#"(str (is-some (some 5)))"#,
    r#"(str (is-none (none :int)))"#,
    r#"(str (unwrap-or (some 7) 0))"#,
    r#"(str (unwrap-or (none :int) 9))"#,
    r#"(str (unwrap-or (ok 5) 0))"#,
    r#"(str (unwrap-or (parse-int "bad") 0))"#,
    r#"(str (unwrap-or (map-ok (parse-int "21") (fn [x :int] (* x 2))) 0))"#,
    r#"(match (map-err (parse-int "bad") (fn [e :string] (str e "!"))) (case (err e) e) (case (ok n) (str n)))"#,
    r#"(str (unwrap-or (map-some (some 3) (fn [x :int] (+ x 4))) 0))"#,
    r#"(str (unwrap-or (and-then (parse-int "3") (fn [x :int] (ok (+ x 1)))) 0))"#,
    r#"(str (unwrap-or (and-then (some 3) (fn [x :int] (some (+ x 2)))) 0))"#,
];

fn build_parity_source() -> String {
    let mut src = String::new();
    src.push_str("(app SemParity\n");
    src.push_str("  (state big :int 3000000000)\n");
    src.push_str("  (derived big-plus :int (+ big 7))\n");
    src.push_str("  (fn state-plus [b :int] :int (+ b 7))\n");
    for (i, expr) in BUILTIN_CASES.iter().enumerate() {
        let _ = writeln!(src, "  (fn c{:03} [] :string {expr})", i + 1);
    }
    src.push_str(
        "  (screen Home\n    (state local-big :int 3000000000)\n    (derived local-plus :int (+ local-big 5))\n    (view (text :id \"root\" :value \"parity\"))))\n",
    );
    src
}

fn case_name(i: usize) -> String {
    format!("c{:03}", i + 1)
}

fn parse_output_lines(label: &str, output: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in output.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            panic!("{label}: malformed output line '{line}'");
        };
        map.insert(k.to_string(), v.to_string());
    }
    map
}

fn swift_sdk_path() -> Option<String> {
    if !std::path::Path::new("/usr/bin/swiftc").exists() {
        return None;
    }
    let out = Command::new("/usr/bin/xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!path.is_empty()).then_some(path)
}

fn run_swift_parity(logic: &str, store: &str, harness: &str) -> Option<Result<String, String>> {
    let sdk = swift_sdk_path()?;
    let dir = PathBuf::from(format!(
        "/tmp/refinel_sem_parity_swift_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create swift parity temp dir");
    let logic_path = dir.join("RefinelLogic.swift");
    let store_path = dir.join("RefinelAppStore.swift");
    let harness_path = dir.join("SemParityMain.swift");
    let bin_path = dir.join("sem_parity_swift");
    let cache_path = PathBuf::from(format!(
        "/tmp/refinel_sem_parity_swift_cache_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&cache_path).expect("create swift parity module cache");
    std::fs::write(&logic_path, logic).expect("write RefinelLogic.swift");
    std::fs::write(&store_path, store).expect("write RefinelAppStore.swift");
    std::fs::write(&harness_path, harness).expect("write SemParityMain.swift");

    let compile = Command::new("/usr/bin/swiftc")
        .arg("-Onone")
        .arg("-swift-version")
        .arg("6")
        .arg("-warnings-as-errors")
        .arg("-sdk")
        .arg(&sdk)
        .arg("-module-cache-path")
        .arg(&cache_path)
        .arg("-o")
        .arg(&bin_path)
        .arg(&logic_path)
        .arg(&store_path)
        .arg(&harness_path)
        .env_remove("DEVELOPER_DIR")
        .env_remove("SDKROOT")
        .env_remove("MACOSX_DEPLOYMENT_TARGET")
        .output()
        .expect("invoke swiftc for sem parity");
    if !compile.status.success() {
        let stderr = String::from_utf8_lossy(&compile.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&cache_path);
        return Some(Err(format!("swiftc failed for sem parity:\n{stderr}")));
    }
    let run = Command::new(&bin_path)
        .output()
        .expect("run sem parity swift binary");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache_path);
    if !run.status.success() {
        return Some(Err(format!(
            "swift parity binary failed (status {:?}):\nSTDOUT:\n{}\nSTDERR:\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        )));
    }
    Some(Ok(String::from_utf8_lossy(&run.stdout).into_owned()))
}

#[test]
fn sem_parity_swift_kotlin_core_all_boundary_cases_and_builtins() {
    let src = build_parity_source();
    for builtin in BUILTIN_PURE_FUNCTIONS {
        assert!(
            src.contains(&format!("({builtin} ")),
            "sem parity case set must exercise builtin '{builtin}'"
        );
    }
    let app = parse_app(&src).unwrap_or_else(|e| panic!("parity app parse failed: {e}"));
    for target in [None, Some(TargetId::SwiftUi), Some(TargetId::Compose)] {
        let report = verify_app_for_target(&src, &app, target);
        assert!(
            report.valid,
            "parity app must verify for target {target:?}: {:?}",
            report.diagnostics
        );
    }

    let rt = Runtime::new(app.clone()).expect("core runtime init");
    let core_big = rt
        .state()
        .get("big")
        .cloned()
        .expect("core state big present");
    assert_eq!(core_big, RuntimeValue::Int(3_000_000_000));
    let core_derived = eval_pure_function(&app, None, "state-plus", &[core_big])
        .expect("core state-plus evaluation");

    let mut expected = BTreeMap::new();
    expected.insert(
        "state-big".to_string(),
        RuntimeValue::Int(3_000_000_000).to_display_string(),
    );
    expected.insert(
        "state-derived".to_string(),
        core_derived.to_display_string(),
    );
    for (i, _) in BUILTIN_CASES.iter().enumerate() {
        let name = case_name(i);
        let value = eval_pure_function(&app, None, &name, &[])
            .unwrap_or_else(|e| panic!("core eval '{name}' failed: {e}"));
        expected.insert(name, value.to_display_string());
    }

    let swift_bundle = compile_swiftui(&app).expect("compile swiftui parity app");
    let compose_bundle = compile_compose(&app).expect("compile compose parity app");

    let mut swift_harness = String::from(
        "import Foundation\nimport SwiftUI\n\n@main\nstruct SemParityMain {\n    @MainActor\n    static func main() {\n        let store = RefinelAppStore()\n",
    );
    swift_harness.push_str("        print(\"state-big=\\(store.big)\")\n");
    swift_harness.push_str("        print(\"state-derived=\\(store.bigPlus)\")\n");
    for i in 0..BUILTIN_CASES.len() {
        let name = case_name(i);
        let _ = writeln!(
            swift_harness,
            "        print(\"{name}=\\(RefinelLogic.{name}())\")"
        );
    }
    swift_harness.push_str("    }\n}\n");

    let mut kotlin_harness = String::from("fun main() {\n    val store = RefinelAppStore()\n");
    kotlin_harness.push_str("    println(\"state-big=\" + store.bigState.value)\n");
    kotlin_harness.push_str("    println(\"state-derived=\" + store.bigPlus)\n");
    for i in 0..BUILTIN_CASES.len() {
        let name = case_name(i);
        let _ = writeln!(
            kotlin_harness,
            "    println(\"{name}=\" + RefinelLogic.{name}())"
        );
    }
    kotlin_harness.push_str("}\n");

    let swift_out = match run_swift_parity(
        &swift_bundle.files["RefinelLogic.swift"],
        &swift_bundle.files["RefinelAppStore.swift"],
        &swift_harness,
    ) {
        Some(Ok(out)) => out,
        Some(Err(err)) => panic!("{err}"),
        None => {
            if std::env::var("REFINEL_ALLOW_SKIP_NATIVE_TESTS").as_deref() == Ok("1") {
                String::new()
            } else {
                panic!("swiftc unavailable for sem parity tests");
            }
        }
    };

    let mut kotlin_files = BTreeMap::new();
    kotlin_files.insert(
        "RefinelLogic.kt".to_string(),
        compose_bundle.files["RefinelLogic.kt"].clone(),
    );
    kotlin_files.insert(
        "RefinelAppStore.kt".to_string(),
        compose_bundle.files["RefinelAppStore.kt"].clone(),
    );
    kotlin_files.insert("ParityMain.kt".to_string(), kotlin_harness);
    let kotlin_out =
        match compose_typecheck::try_run_kotlin_main_batch(&kotlin_files, "ParityMainKt") {
            Some(Ok(out)) => out,
            Some(Err(err)) => panic!("kotlin parity batch failed:\n{err}"),
            None => {
                if std::env::var("REFINEL_ALLOW_SKIP_NATIVE_TESTS").as_deref() == Ok("1") {
                    String::new()
                } else {
                    panic!("kotlinc unavailable for sem parity tests");
                }
            }
        };

    let check = |label: &str, out: &str| {
        if out.is_empty() {
            return;
        }
        let actual = parse_output_lines(label, out);
        for (key, exp) in &expected {
            let act = actual
                .get(key)
                .unwrap_or_else(|| panic!("{label}: missing output key '{key}'"));
            assert_eq!(
                act, exp,
                "{label}: mismatch for '{key}' (core={exp}, {label}={act})"
            );
        }
        assert_eq!(
            actual.len(),
            expected.len(),
            "{label}: output key count mismatch"
        );
    };
    if std::env::var("REFINEL_ALLOW_SKIP_NATIVE_TESTS").as_deref() != Ok("1") {
        assert!(
            !swift_out.trim().is_empty(),
            "swift parity produced no output"
        );
        assert!(
            !kotlin_out.trim().is_empty(),
            "kotlin parity produced no output"
        );
    }
    check("swift", &swift_out);
    check("kotlin", &kotlin_out);
}

#[test]
fn expression_codegen_uses_sem_ir_without_raw_operator_constructors() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for rel in ["src/swiftui/expr.rs", "src/compose/expr.rs"] {
        let src = std::fs::read_to_string(root.join(rel)).expect("read expr source");
        for forbidden in [
            "BinaryOp",
            "UnaryOp",
            "SwiftExpr::binary(",
            "SwiftExpr::unary(",
            "SwiftExpr::ui_binary(",
            "SwiftExpr::ui_unary(",
            "SwiftExpr::StrInterp",
            "KotlinExpr::binary(",
            "KotlinExpr::unary(",
            "KotlinExpr::ui_binary(",
            "KotlinExpr::ui_unary(",
            "KotlinExpr::StrTemplate",
        ] {
            assert!(
                !src.contains(forbidden),
                "{rel} must not use raw operator constructor or AST op type `{forbidden}`"
            );
        }
        assert!(
            src.contains("lower_expr"),
            "{rel} must lower expressions through refinel_core::sem_ir"
        );
    }
}
