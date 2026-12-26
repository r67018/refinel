use refinel_codegen::ContractStep;
use refinel_core::ast::{App, LiteralValue, PropValue, ViewKind, ViewNode};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const WORKER_JAVA_SOURCE: &str = r#"
import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.InputStreamReader;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Base64;
import java.util.List;
import org.jetbrains.kotlin.cli.common.ExitCode;
import org.jetbrains.kotlin.cli.jvm.K2JVMCompiler;
import org.junit.runner.JUnitCore;
import org.junit.runner.Result;
import org.junit.runner.notification.Failure;

public class ComposeTypecheckWorker {
    public static void main(String[] args) throws Exception {
        String pluginJar = args[0];
        String fullCp = args[1];
        String testFullCp = args[2];
        K2JVMCompiler compiler = new K2JVMCompiler();
        PrintStream realOut = System.out;
        BufferedReader reader = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        String line;
        while ((line = reader.readLine()) != null) {
            if (line.isEmpty()) continue;
            String[] parts = line.split("\t");
            String cmd = parts[0];
            if ("TYPECHECK".equals(cmd)) {
                String outDir = parts[1];
                List<String> cliArgs = new ArrayList<>();
                cliArgs.add("-Xplugin=" + pluginJar);
                cliArgs.add("-classpath");
                cliArgs.add(fullCp);
                cliArgs.add("-no-stdlib");
                cliArgs.add("-jvm-target");
                cliArgs.add("17");
                cliArgs.add("-Werror");
                cliArgs.add("-d");
                cliArgs.add(outDir);
                for (int i = 2; i < parts.length; i++) {
                    cliArgs.add(parts[i]);
                }
                ByteArrayOutputStream baos = new ByteArrayOutputStream();
                PrintStream ps = new PrintStream(baos, true, "UTF-8");
                ExitCode code = compiler.exec(ps, cliArgs.toArray(new String[0]));
                ps.flush();
                String diag = Base64.getEncoder().encodeToString(baos.toByteArray());
                realOut.println(code.getCode() + "\t" + diag);
                realOut.flush();
            } else if ("RUN_CONTRACT".equals(cmd)) {
                String outDir = parts[1];
                String testClassFqcn = parts[2];
                List<String> cliArgs = new ArrayList<>();
                cliArgs.add("-Xplugin=" + pluginJar);
                cliArgs.add("-classpath");
                cliArgs.add(testFullCp);
                cliArgs.add("-no-stdlib");
                cliArgs.add("-jvm-target");
                cliArgs.add("17");
                cliArgs.add("-Werror");
                cliArgs.add("-d");
                cliArgs.add(outDir);
                for (int i = 3; i < parts.length; i++) {
                    cliArgs.add(parts[i]);
                }
                ByteArrayOutputStream baos = new ByteArrayOutputStream();
                PrintStream ps = new PrintStream(baos, true, "UTF-8");
                ExitCode code = compiler.exec(ps, cliArgs.toArray(new String[0]));
                ps.flush();
                if (code != ExitCode.OK) {
                    String diag = Base64.getEncoder().encodeToString(baos.toByteArray());
                    realOut.println(code.getCode() + "\t" + diag);
                    realOut.flush();
                    continue;
                }
                ByteArrayOutputStream testOut = new ByteArrayOutputStream();
                PrintStream testPs = new PrintStream(testOut, true, "UTF-8");
                int exitCode = 0;
                try {
                    System.setOut(testPs);
                    Class<?> testClass = Class.forName(testClassFqcn);
                    Result result = JUnitCore.runClasses(testClass);
                    if (!result.wasSuccessful()) {
                        exitCode = 2;
                        for (Failure f : result.getFailures()) {
                            testPs.println(f.toString());
                            testPs.println(f.getTrace());
                        }
                    }
                } catch (Throwable t) {
                    exitCode = 2;
                    t.printStackTrace(testPs);
                } finally {
                    System.setOut(realOut);
                    testPs.flush();
                }
                String diag = Base64.getEncoder().encodeToString(testOut.toByteArray());
                realOut.println(exitCode + "\t" + diag);
                realOut.flush();
            } else if ("RUN_MAIN".equals(cmd)) {
                String outDir = parts[1];
                String mainClass = parts[2];
                List<String> cliArgs = new ArrayList<>();
                cliArgs.add("-Xplugin=" + pluginJar);
                cliArgs.add("-classpath");
                cliArgs.add(fullCp);
                cliArgs.add("-no-stdlib");
                cliArgs.add("-jvm-target");
                cliArgs.add("17");
                cliArgs.add("-Werror");
                cliArgs.add("-d");
                cliArgs.add(outDir);
                for (int i = 3; i < parts.length; i++) {
                    cliArgs.add(parts[i]);
                }
                ByteArrayOutputStream compileOut = new ByteArrayOutputStream();
                PrintStream compilePs = new PrintStream(compileOut, true, "UTF-8");
                ExitCode code = compiler.exec(compilePs, cliArgs.toArray(new String[0]));
                compilePs.flush();
                if (code != ExitCode.OK) {
                    String diag = Base64.getEncoder().encodeToString(compileOut.toByteArray());
                    realOut.println(code.getCode() + "\t" + diag);
                    realOut.flush();
                    continue;
                }
                String javaBin = System.getProperty("java.home") + "/bin/java";
                ProcessBuilder pb = new ProcessBuilder(javaBin, "-cp", outDir + java.io.File.pathSeparator + fullCp, mainClass);
                pb.redirectErrorStream(true);
                Process proc = pb.start();
                ByteArrayOutputStream runOut = new ByteArrayOutputStream();
                byte[] buf = new byte[8192];
                int n;
                while ((n = proc.getInputStream().read(buf)) > 0) {
                    runOut.write(buf, 0, n);
                }
                int exit = proc.waitFor();
                String diag = Base64.getEncoder().encodeToString(runOut.toByteArray());
                realOut.println(exit + "\t" + diag);
                realOut.flush();
            } else {
                String msg = "unknown command: " + cmd;
                realOut.println("3\t" + Base64.getEncoder().encodeToString(msg.getBytes(StandardCharsets.UTF_8)));
                realOut.flush();
            }
        }
        System.exit(0);
    }
}
"#;

const LOCK_TIMEOUT: Duration = Duration::from_secs(180);
const LOCK_POLL_INTERVAL: Duration = Duration::from_millis(100);

struct Toolchain {
    android_sdk: PathBuf,
    java_home: PathBuf,
    java_bin: PathBuf,
    javac_bin: PathBuf,
    gradle_bin: PathBuf,
}

struct ResolvedConfig {
    java_bin: PathBuf,
    worker_dir: PathBuf,
    boot: String,
    compiler_cp: String,
    test_cp: String,
    full_cp: String,
    test_compile_full_cp: String,
    plugin_jar: String,
    robo_dep_dir: String,
}

struct ChildWorker {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    #[allow(dead_code)]
    slot_classes_dir: PathBuf,
}

struct WorkerPool {
    config: ResolvedConfig,
    slots: [Mutex<Option<ChildWorker>>; 2],
    next_wait_slot: AtomicUsize,
}

struct InitLockGuard(PathBuf);

impl Drop for InitLockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

static WORKER_POOL: OnceLock<Option<WorkerPool>> = OnceLock::new();
static BUNDLE_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub fn allow_skip_native_tests() -> bool {
    std::env::var("REFINEL_ALLOW_SKIP_NATIVE_TESTS").as_deref() == Ok("1")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn target_dir() -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => repo_root().join("target"),
    }
}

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

fn is_valid_android_sdk(sdk: &Path) -> bool {
    let platforms = sdk.join("platforms");
    let Ok(entries) = std::fs::read_dir(platforms) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name.starts_with("android-") && entry.path().join("android.jar").is_file()
    })
}

fn find_android_sdk() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(val) = std::env::var_os(var)
            && !val.is_empty()
        {
            candidates.push(PathBuf::from(val));
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        candidates.push(home.join("Library/Android/sdk"));
        candidates.push(home.join("Android/Sdk"));
    }
    candidates.into_iter().find(|p| is_valid_android_sdk(p))
}

fn javac_works(javac: &Path) -> bool {
    javac.is_file()
        && Command::new(javac)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
}

fn jdk_from_home(home: &Path) -> Option<(PathBuf, PathBuf, PathBuf)> {
    let bin = home.join("bin");
    let java = bin.join("java");
    let javac = bin.join("javac");
    if java.is_file() && javac_works(&javac) {
        let canonical_home = javac
            .canonicalize()
            .ok()
            .and_then(|p| p.parent().and_then(Path::parent).map(Path::to_path_buf))
            .unwrap_or_else(|| home.to_path_buf());
        Some((canonical_home, java, javac))
    } else {
        None
    }
}

fn find_jdk_recursive(dir: &Path, depth: usize) -> Option<(PathBuf, PathBuf, PathBuf)> {
    if depth == 0 {
        return None;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(found) = jdk_from_home(&path) {
            return Some(found);
        }
        subdirs.push(path);
    }
    subdirs.sort();
    for sub in subdirs {
        if let Some(found) = find_jdk_recursive(&sub, depth - 1) {
            return Some(found);
        }
    }
    None
}

fn find_jdk() -> Option<(PathBuf, PathBuf, PathBuf)> {
    if let Some(val) = std::env::var_os("JAVA_HOME")
        && !val.is_empty()
        && let Some(found) = jdk_from_home(&PathBuf::from(val))
    {
        return Some(found);
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let java = dir.join("java");
            let javac = dir.join("javac");
            if java.is_file() && javac_works(&javac) {
                let home = javac
                    .canonicalize()
                    .ok()
                    .and_then(|p| p.parent().and_then(Path::parent).map(Path::to_path_buf))
                    .or_else(|| dir.parent().map(Path::to_path_buf))?;
                return Some((home, java, javac));
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let jdks_dir = home.join(".gradle/jdks");
        if let Some(found) = find_jdk_recursive(&jdks_dir, 4) {
            return Some(found);
        }
    }
    None
}

fn find_gradle_in_dir(dir: &Path, depth: usize) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let candidate = path.join("bin/gradle");
            if candidate.is_file() {
                return Some(candidate);
            }
            subdirs.push(path);
        }
    }
    subdirs.sort();
    for sub in subdirs {
        if let Some(found) = find_gradle_in_dir(&sub, depth - 1) {
            return Some(found);
        }
    }
    None
}

fn find_gradle() -> Option<PathBuf> {
    if let Some(val) = std::env::var_os("GRADLE_BIN")
        && !val.is_empty()
    {
        let p = PathBuf::from(val);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("gradle");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let dists_dir = home.join(".gradle/wrapper/dists");
        if let Ok(entries) = std::fs::read_dir(dists_dir) {
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("gradle-8."))
                })
                .collect();
            dirs.sort();
            for d in dirs.into_iter().rev() {
                if let Some(found) = find_gradle_in_dir(&d, 4) {
                    return Some(found);
                }
            }
        }
    }
    None
}

fn discover_toolchain() -> Option<Toolchain> {
    let android_sdk = find_android_sdk();
    let jdk = find_jdk();
    let gradle_bin = find_gradle();

    let mut missing = Vec::new();
    if android_sdk.is_none() {
        missing.push("Android SDK with platforms/android-*/android.jar");
    }
    if jdk.is_none() {
        missing.push("JDK (java + javac)");
    }
    if gradle_bin.is_none() {
        missing.push("Gradle 8.x");
    }

    if !missing.is_empty() {
        if allow_skip_native_tests() {
            return None;
        }
        panic!(
            "missing required native test tool(s): {} (set REFINEL_ALLOW_SKIP_NATIVE_TESTS=1 to skip explicitly)",
            missing.join(", ")
        );
    }

    let (java_home, java_bin, javac_bin) = jdk.unwrap();
    Some(Toolchain {
        android_sdk: android_sdk.unwrap(),
        java_home,
        java_bin,
        javac_bin,
        gradle_bin: gradle_bin.unwrap(),
    })
}

fn acquire_init_lock(cache_dir: &Path) -> InitLockGuard {
    std::fs::create_dir_all(cache_dir).expect("create compose-typecheck cache dir");
    let lock_dir = cache_dir.join(".init.lock");
    let deadline = Instant::now() + LOCK_TIMEOUT;
    loop {
        match std::fs::create_dir(&lock_dir) {
            Ok(()) => return InitLockGuard(lock_dir),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Ok(meta) = std::fs::metadata(&lock_dir)
                    && let Ok(modified) = meta.modified()
                    && SystemTime::now()
                        .duration_since(modified)
                        .is_ok_and(|age| age > LOCK_TIMEOUT)
                {
                    let _ = std::fs::remove_dir(&lock_dir);
                    continue;
                }
                if Instant::now() >= deadline {
                    panic!(
                        "timed out waiting for compose-typecheck lock at {}",
                        lock_dir.display()
                    );
                }
                std::thread::sleep(LOCK_POLL_INTERVAL);
            }
            Err(err) => panic!(
                "failed to acquire compose-typecheck lock {}: {err}",
                lock_dir.display()
            ),
        }
    }
}

fn all_cp_entries_exist(cp: &str) -> bool {
    !cp.is_empty() && std::env::split_paths(cp).all(|p| !p.as_os_str().is_empty() && p.exists())
}

fn robo_dep_dir_has_required_jars(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut has_sdk34 = false;
    let mut has_sdk35 = false;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.ends_with(".jar") || !entry.path().is_file() {
            continue;
        }
        if name.starts_with("android-all-instrumented-14-") {
            has_sdk34 = true;
        } else if name.starts_with("android-all-instrumented-15-") {
            has_sdk35 = true;
        }
    }
    has_sdk34 && has_sdk35
}

fn test_classpath_has_native_runtime(cp: &str) -> bool {
    std::env::split_paths(cp).any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.starts_with("nativeruntime-dist-compat-") && name.ends_with(".jar")
            })
    })
}

fn parse_config_file(
    path: &Path,
) -> Option<(String, String, String, String, String, String, String)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut boot = None;
    let mut classpath = None;
    let mut compiler = None;
    let mut plugin = None;
    let mut test_classpath = None;
    let mut test_compile_classpath = None;
    let mut robo_dep_dir = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("BOOT=") {
            boot = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("CLASSPATH=") {
            classpath = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("COMPILER=") {
            compiler = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("PLUGIN=") {
            plugin = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("TEST_CLASSPATH=") {
            test_classpath = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("TEST_COMPILE_CLASSPATH=") {
            test_compile_classpath = Some(v.to_string());
        } else if let Some(v) = line.strip_prefix("ROBOLECTRIC_DEP_DIR=") {
            robo_dep_dir = Some(v.to_string());
        }
    }
    let boot = boot?;
    let classpath = classpath?;
    let compiler = compiler?;
    let plugin = plugin?;
    let test_classpath = test_classpath?;
    let test_compile_classpath = test_compile_classpath?;
    let robo_dep_dir = robo_dep_dir?;
    if all_cp_entries_exist(&boot)
        && all_cp_entries_exist(&classpath)
        && all_cp_entries_exist(&compiler)
        && all_cp_entries_exist(&plugin)
        && all_cp_entries_exist(&test_classpath)
        && all_cp_entries_exist(&test_compile_classpath)
        && test_classpath_has_native_runtime(&test_classpath)
        && robo_dep_dir_has_required_jars(Path::new(&robo_dep_dir))
    {
        Some((
            boot,
            classpath,
            compiler,
            plugin,
            test_classpath,
            test_compile_classpath,
            robo_dep_dir,
        ))
    } else {
        None
    }
}

fn run_gradle_export(tc: &Toolchain, out_file: &Path, offline: bool) -> std::process::Output {
    let android_dir = repo_root().join("android/RefinelDevKit");
    let prop_arg = format!("-PrefinelTypecheckConfigOut={}", out_file.display());
    let mut cmd = Command::new(&tc.gradle_bin);
    cmd.arg("--no-daemon")
        .arg("-p")
        .arg(&android_dir)
        .arg(":refinel-devkit:writeComposeTypecheckConfig")
        .arg(&prop_arg)
        .arg("-q");
    if offline {
        cmd.arg("--offline");
    }
    cmd.env("JAVA_HOME", &tc.java_home)
        .env("ANDROID_HOME", &tc.android_sdk)
        .env("ANDROID_SDK_ROOT", &tc.android_sdk)
        .output()
        .expect("failed to invoke gradle writeComposeTypecheckConfig")
}

fn resolve_config(tc: &Toolchain) -> ResolvedConfig {
    let root = repo_root();
    let cache_dir = target_dir().join("compose-typecheck");
    let _lock = acquire_init_lock(&cache_dir);

    let root_gradle =
        std::fs::read(root.join("android/RefinelDevKit/build.gradle.kts")).unwrap_or_default();
    let mod_gradle =
        std::fs::read(root.join("android/RefinelDevKit/refinel-devkit/build.gradle.kts"))
            .unwrap_or_default();
    let props =
        std::fs::read(root.join("android/RefinelDevKit/gradle.properties")).unwrap_or_default();
    let sdk_bytes = tc.android_sdk.to_string_lossy().as_bytes().to_vec();
    let fingerprint = fnv1a_hex(&[&root_gradle, &mod_gradle, &props, &sdk_bytes]);

    let config_path = cache_dir.join(format!("config-v4-{fingerprint}.txt"));
    let (boot, classpath, compiler_cp, plugin_cp, test_cp, test_compile_cp, robo_dep_dir) =
        match parse_config_file(&config_path) {
            Some(parsed) => parsed,
            None => {
                let tmp_path = cache_dir.join(format!(
                    "config-v4-{fingerprint}.{}.tmp",
                    std::process::id()
                ));
                let _ = std::fs::remove_file(&tmp_path);
                let mut output = run_gradle_export(tc, &tmp_path, true);
                if !output.status.success() {
                    output = run_gradle_export(tc, &tmp_path, false);
                }
                if !output.status.success() {
                    let _ = std::fs::remove_file(&tmp_path);
                    panic!(
                        "gradle :refinel-devkit:writeComposeTypecheckConfig failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                std::fs::rename(&tmp_path, &config_path)
                    .expect("atomically move compose typecheck config");
                parse_config_file(&config_path).expect(
                    "exported compose typecheck config is missing or has nonexistent entries",
                )
            }
        };

    let plugin_jar = std::env::split_paths(&plugin_cp)
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains("kotlin-compose-compiler-plugin-embeddable"))
        })
        .unwrap_or_else(|| panic!("compose compiler plugin jar not found in PLUGIN={plugin_cp}"))
        .to_string_lossy()
        .into_owned();

    let sep = if cfg!(windows) { ";" } else { ":" };
    let full_cp = format!("{boot}{sep}{classpath}");
    let test_compile_full_cp = format!("{boot}{sep}{test_compile_cp}");

    let worker_dir = cache_dir.join("worker");
    let worker_hash = fnv1a_hex(&[
        WORKER_JAVA_SOURCE.as_bytes(),
        compiler_cp.as_bytes(),
        test_cp.as_bytes(),
    ]);
    let hash_file = worker_dir.join(".source-hash");
    let class_file = worker_dir.join("ComposeTypecheckWorker.class");
    let up_to_date = class_file.is_file()
        && std::fs::read_to_string(&hash_file)
            .ok()
            .as_deref()
            .map(str::trim)
            == Some(worker_hash.as_str());

    if !up_to_date {
        std::fs::create_dir_all(&worker_dir).expect("create compose typecheck worker dir");
        let java_src = worker_dir.join("ComposeTypecheckWorker.java");
        std::fs::write(&java_src, WORKER_JAVA_SOURCE).expect("write ComposeTypecheckWorker.java");
        let javac_cp = format!("{compiler_cp}{sep}{test_cp}");
        let output = Command::new(&tc.javac_bin)
            .arg("-cp")
            .arg(&javac_cp)
            .arg("-d")
            .arg(&worker_dir)
            .arg(&java_src)
            .output()
            .expect("failed to compile ComposeTypecheckWorker.java");
        if !output.status.success() {
            panic!(
                "javac failed for ComposeTypecheckWorker.java:\nSTDOUT:\n{}\nSTDERR:\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        std::fs::write(&hash_file, &worker_hash).expect("write worker source hash");
    }

    ResolvedConfig {
        java_bin: tc.java_bin.clone(),
        worker_dir,
        boot,
        compiler_cp,
        test_cp,
        full_cp,
        test_compile_full_cp,
        plugin_jar,
        robo_dep_dir,
    }
}

fn spawn_worker(cfg: &ResolvedConfig, slot_idx: usize) -> ChildWorker {
    let slot_classes_dir = std::env::temp_dir().join(format!(
        "refinel_compose_slot_{}_{slot_idx}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&slot_classes_dir);
    std::fs::create_dir_all(&slot_classes_dir).expect("create compose worker slot classes dir");
    let sep = if cfg!(windows) { ";" } else { ":" };
    let cp = format!(
        "{}{sep}{}{sep}{}{sep}{}{sep}{}",
        cfg.worker_dir.display(),
        slot_classes_dir.display(),
        cfg.test_cp,
        cfg.compiler_cp,
        cfg.boot
    );
    let mut child = Command::new(&cfg.java_bin)
        .current_dir(repo_root().join("android/RefinelDevKit/refinel-devkit"))
        .arg("-Xmx2048m")
        .arg("-Djava.awt.headless=true")
        .arg("-Drobolectric.offline=true")
        .arg(format!("-Drobolectric.dependency.dir={}", cfg.robo_dep_dir))
        .arg(format!(
            "-Drobolectric.logging={}",
            std::env::temp_dir()
                .join("refinel-robolectric.log")
                .display()
        ))
        .arg("-cp")
        .arg(cp)
        .arg("ComposeTypecheckWorker")
        .arg(&cfg.plugin_jar)
        .arg(&cfg.full_cp)
        .arg(&cfg.test_compile_full_cp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("failed to spawn ComposeTypecheckWorker JVM");
    let stdin = child.stdin.take().expect("worker stdin");
    let stdout = BufReader::new(child.stdout.take().expect("worker stdout"));
    ChildWorker {
        _child: child,
        stdin,
        stdout,
        slot_classes_dir,
    }
}

fn acquire_slot(pool: &WorkerPool) -> (usize, MutexGuard<'_, Option<ChildWorker>>) {
    if let Ok(guard) = pool.slots[0].try_lock() {
        return (0, guard);
    }
    if let Ok(guard) = pool.slots[1].try_lock() {
        return (1, guard);
    }
    let idx = pool.next_wait_slot.fetch_add(1, Ordering::Relaxed) % 2;
    let guard = pool.slots[idx]
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (idx, guard)
}

fn decode_base64(input: &str) -> Vec<u8> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut i = 0;
    while i + 3 < bytes.len() {
        let a = val(bytes[i]).unwrap_or(0);
        let b = val(bytes[i + 1]).unwrap_or(0);
        let c_pad = bytes[i + 2] == b'=';
        let d_pad = bytes[i + 3] == b'=';
        let c = if c_pad {
            0
        } else {
            val(bytes[i + 2]).unwrap_or(0)
        };
        let d = if d_pad {
            0
        } else {
            val(bytes[i + 3]).unwrap_or(0)
        };
        out.push((a << 2) | (b >> 4));
        if !c_pad {
            out.push((b << 4) | (c >> 2));
        }
        if !d_pad {
            out.push((c << 6) | d);
        }
        i += 4;
    }
    out
}

fn worker_pool() -> Option<&'static WorkerPool> {
    WORKER_POOL
        .get_or_init(|| {
            let tc = discover_toolchain()?;
            let config = resolve_config(&tc);
            Some(WorkerPool {
                config,
                slots: [Mutex::new(None), Mutex::new(None)],
                next_wait_slot: AtomicUsize::new(0),
            })
        })
        .as_ref()
}

fn send_on_slot(slot: &mut Option<ChildWorker>, req: &str) -> Result<(String, String), String> {
    let worker = slot.as_mut().expect("worker initialized");
    if let Err(err) = worker
        .stdin
        .write_all(req.as_bytes())
        .and_then(|()| worker.stdin.flush())
    {
        *slot = None;
        return Err(format!(
            "failed to send request to ComposeTypecheckWorker: {err}"
        ));
    }
    let mut resp = String::new();
    match worker.stdout.read_line(&mut resp) {
        Ok(0) => {
            *slot = None;
            Err("ComposeTypecheckWorker exited unexpectedly".to_string())
        }
        Ok(_) => {
            let trimmed = resp.trim_end_matches(&['\r', '\n'][..]);
            let (code_str, b64) = trimmed.split_once('\t').unwrap_or((trimmed, ""));
            let diag = String::from_utf8_lossy(&decode_base64(b64)).into_owned();
            Ok((code_str.to_string(), diag))
        }
        Err(err) => {
            *slot = None;
            Err(format!(
                "failed to read ComposeTypecheckWorker response: {err}"
            ))
        }
    }
}

fn send_worker_request(pool: &WorkerPool, req: &str) -> Result<(String, String), String> {
    let (slot_idx, mut slot) = acquire_slot(pool);
    if slot.is_none() {
        *slot = Some(spawn_worker(&pool.config, slot_idx));
    }
    send_on_slot(&mut slot, req)
}

#[allow(dead_code)]
pub fn is_compose_typecheck_available() -> bool {
    worker_pool().is_some()
}

#[allow(dead_code)]
pub fn try_compose_typecheck_bundle(
    files: &BTreeMap<String, String>,
) -> Option<Result<(), String>> {
    let pool = worker_pool()?;
    let id = BUNDLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_dir =
        std::env::temp_dir().join(format!("refinel_compose_tc_{}_{}", std::process::id(), id));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let src_dir = tmp_dir.join("src");
    let cls_dir = tmp_dir.join("classes");
    std::fs::create_dir_all(&src_dir).expect("create compose typecheck src dir");
    std::fs::create_dir_all(&cls_dir).expect("create compose typecheck classes dir");

    let mut kt_paths = Vec::new();
    for (name, content) in files {
        if name.ends_with(".kt") {
            let p = src_dir.join(name);
            std::fs::write(&p, content).expect("write generated kt file");
            kt_paths.push(p);
        }
    }

    let result = if kt_paths.is_empty() {
        Ok(())
    } else {
        let mut req = format!("TYPECHECK\t{}", cls_dir.to_string_lossy());
        for p in &kt_paths {
            req.push('\t');
            req.push_str(&p.to_string_lossy());
        }
        req.push('\n');

        match send_worker_request(pool, &req) {
            Ok((code_str, _diag)) if code_str == "0" => Ok(()),
            Ok((code_str, diag)) => {
                let rendered_files = files
                    .iter()
                    .filter(|(k, _)| k.ends_with(".kt"))
                    .map(|(k, v)| format!("=== {k} ===\n{v}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                Err(format!(
                    "kotlinc exited with code {code_str}:\n{}\n--- GENERATED FILES ---\n{rendered_files}",
                    diag.trim()
                ))
            }
            Err(err) => Err(err),
        }
    };

    let _ = std::fs::remove_dir_all(&tmp_dir);
    Some(result)
}

#[allow(dead_code)]
pub fn try_run_kotlin_main_batch(
    files: &BTreeMap<String, String>,
    main_class: &str,
) -> Option<Result<String, String>> {
    let pool = worker_pool()?;
    let id = BUNDLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_dir =
        std::env::temp_dir().join(format!("refinel_kotlin_main_{}_{}", std::process::id(), id));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let src_dir = tmp_dir.join("src");
    let cls_dir = tmp_dir.join("classes");
    std::fs::create_dir_all(&src_dir).expect("create kotlin main src dir");
    std::fs::create_dir_all(&cls_dir).expect("create kotlin main classes dir");
    let mut kt_paths = Vec::new();
    for (name, content) in files {
        if name.ends_with(".kt") {
            let p = src_dir.join(name);
            std::fs::write(&p, content).expect("write kotlin main source");
            kt_paths.push(p);
        }
    }
    let mut req = format!("RUN_MAIN\t{}\t{}", cls_dir.to_string_lossy(), main_class);
    for p in &kt_paths {
        req.push('\t');
        req.push_str(&p.to_string_lossy());
    }
    req.push('\n');
    let result = match send_worker_request(pool, &req) {
        Ok((code_str, diag)) => {
            if code_str == "0" {
                Ok(diag)
            } else {
                Err(format!(
                    "kotlin batch exited with code {code_str}:\n{}",
                    diag.trim()
                ))
            }
        }
        Err(err) => Err(err),
    };
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Some(result)
}

#[allow(dead_code)]
pub fn compose_typecheck_bundle(files: &BTreeMap<String, String>, label: &str) {
    if let Some(Err(err)) = try_compose_typecheck_bundle(files) {
        panic!("compose typecheck failed for {label}:\n{err}");
    }
}

#[allow(dead_code)]
fn prepend_kotlin_package(src: &str, pkg: &str) -> String {
    let mut lines = src.lines();
    let mut head = String::new();
    let mut inserted = false;
    let mut out = String::with_capacity(src.len() + pkg.len() + 16);
    for line in &mut lines {
        let trimmed = line.trim_start();
        if !inserted && trimmed.starts_with("@file:") {
            head.push_str(line);
            head.push('\n');
            continue;
        }
        if !inserted {
            out.push_str(&head);
            let _ = writeln!(out, "package {pkg}");
            out.push('\n');
            inserted = true;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !inserted {
        out.push_str(&head);
        let _ = writeln!(out, "package {pkg}");
    }
    out
}

#[allow(dead_code)]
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

#[allow(dead_code)]
fn kotlin_ident(raw: &str) -> String {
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
    if matches!(
        out.as_str(),
        "as" | "break"
            | "class"
            | "continue"
            | "do"
            | "else"
            | "false"
            | "for"
            | "fun"
            | "if"
            | "in"
            | "interface"
            | "is"
            | "null"
            | "object"
            | "package"
            | "return"
            | "super"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typealias"
            | "typeof"
            | "val"
            | "var"
            | "when"
            | "while"
    ) {
        format!("`{out}`")
    } else {
        out
    }
}

#[allow(dead_code)]
fn kotlin_long_lit(value: i64) -> String {
    if value == i64::MIN {
        "Long.MIN_VALUE".to_string()
    } else {
        format!("{value}L")
    }
}

#[allow(dead_code)]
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
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[allow(dead_code)]
fn screen_composable_name(name: &str) -> String {
    let pascal = pascal_case(name);
    if pascal.ends_with("Screen") {
        pascal
    } else {
        format!("{pascal}Screen")
    }
}

#[allow(dead_code)]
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

#[allow(dead_code)]
fn choice_item_info(app: &App, node_id: &str, value: &str) -> (Option<String>, String, usize) {
    let Some(node) = app
        .screens
        .first()
        .and_then(|s| find_ast_node(&s.view, node_id))
    else {
        return (None, value.to_string(), 0);
    };
    let items: Vec<&ViewNode> = node
        .children
        .iter()
        .filter(|ch| matches!(ch.kind, ViewKind::Option | ViewKind::Tab))
        .collect();
    if !items.is_empty() {
        for (idx, ch) in items.iter().enumerate() {
            let val = ch
                .prop("value")
                .and_then(|p| match &p.value {
                    PropValue::Literal(LiteralValue::Str(s)) => Some(s.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            if val == value {
                let label = ch
                    .prop("label")
                    .and_then(|p| match &p.value {
                        PropValue::Literal(LiteralValue::Str(s)) => Some(s.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| value.to_string());
                return (ch.id.clone(), label, idx);
            }
        }
    }
    if let Some(opts) = node.prop("options").and_then(|p| match &p.value {
        PropValue::Expr {
            expr: refinel_core::ast::Expr::ListLiteral { items, .. },
            ..
        } => Some(items),
        _ => None,
    }) {
        for (idx, item) in opts.iter().enumerate() {
            if let refinel_core::ast::Expr::Str(s, _) = item
                && s == value
            {
                return (None, s.clone(), idx);
            }
        }
    }
    (None, value.to_string(), 0)
}

#[allow(dead_code)]
fn generate_compose_contract_test(
    pkg: &str,
    app: &App,
    files: &BTreeMap<String, String>,
    steps: &[ContractStep],
) -> String {
    let first_screen = screen_composable_name(&app.screens[0].name);
    let has_store = files.contains_key("RefinelAppStore.kt");
    let store_needs_context = files
        .get("RefinelAppStore.kt")
        .is_some_and(|s| s.contains("context: Context"));
    let app_state_names: BTreeSet<&str> = app.states.iter().map(|s| s.name.as_str()).collect();

    let mut body = String::new();
    for (idx, step) in steps.iter().enumerate() {
        let _ = writeln!(body, "        // Step {idx}: {:?}", step);
        match *step {
            ContractStep::SetBool { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} SetBool({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.runOnIdle {{ store.{}State.value = {value} }}; rule.waitForIdle()",
                    kotlin_ident(state)
                );
            }
            ContractStep::SetInt { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} SetInt({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.runOnIdle {{ store.{}State.value = {} }}; rule.waitForIdle()",
                    kotlin_ident(state),
                    kotlin_long_lit(value)
                );
            }
            ContractStep::SetFloat { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} SetFloat({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.runOnIdle {{ store.{}State.value = {value:?} }}; rule.waitForIdle()",
                    kotlin_ident(state)
                );
            }
            ContractStep::SetString { state, value } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} SetString({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.runOnIdle {{ store.{}State.value = {} }}; rule.waitForIdle()",
                    kotlin_ident(state),
                    kotlin_string_lit(value)
                );
            }
            ContractStep::ExpectBool { state, expected } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} ExpectBool({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.waitForIdle(); assertEquals(\"step {idx} state '{state}'\", {expected}, store.{}State.value)",
                    kotlin_ident(state)
                );
            }
            ContractStep::ExpectInt { state, expected } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} ExpectInt({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.waitForIdle(); assertEquals(\"step {idx} state '{state}'\", {}, store.{}State.value)",
                    kotlin_long_lit(expected),
                    kotlin_ident(state)
                );
            }
            ContractStep::ExpectFloat {
                state,
                expected,
                tolerance,
            } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} ExpectFloat({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.waitForIdle(); assertEquals(\"step {idx} state '{state}'\", {expected:?}, store.{}State.value, {tolerance:?})",
                    kotlin_ident(state)
                );
            }
            ContractStep::ExpectString { state, expected } => {
                assert!(
                    has_store && app_state_names.contains(state),
                    "Compose contract step {idx} ExpectString({state}): state must be declared at (app ...) level"
                );
                let _ = writeln!(
                    body,
                    "        rule.waitForIdle(); assertEquals(\"step {idx} state '{state}'\", {}, store.{}State.value)",
                    kotlin_string_lit(expected),
                    kotlin_ident(state)
                );
            }
            ContractStep::ExpectNodeExists(node_id) => {
                let _ = writeln!(
                    body,
                    "        expectNodeExists({idx}, {})",
                    kotlin_string_lit(node_id)
                );
            }
            ContractStep::ExpectNodeAbsent(node_id) => {
                let _ = writeln!(
                    body,
                    "        expectNodeAbsent({idx}, {})",
                    kotlin_string_lit(node_id)
                );
            }
            ContractStep::Tap(node_id) => {
                let _ = writeln!(
                    body,
                    "        tapNode({idx}, {})",
                    kotlin_string_lit(node_id)
                );
            }
            ContractStep::ToggleControl(node_id) => {
                let kind = app
                    .screens
                    .first()
                    .and_then(|s| find_ast_node(&s.view, node_id))
                    .map(|n| n.kind.as_str())
                    .unwrap_or("toggle");
                let _ = writeln!(
                    body,
                    "        toggleNode({idx}, {}, {})",
                    kotlin_string_lit(node_id),
                    kotlin_string_lit(kind)
                );
            }
            ContractStep::InputText { node_id, value } => {
                let _ = writeln!(
                    body,
                    "        inputText({idx}, {}, {})",
                    kotlin_string_lit(node_id),
                    kotlin_string_lit(value)
                );
            }
            ContractStep::Submit(node_id) => {
                let _ = writeln!(
                    body,
                    "        submitText({idx}, {})",
                    kotlin_string_lit(node_id)
                );
            }
            ContractStep::AdjustSlider { node_id, value } => {
                let _ = writeln!(
                    body,
                    "        adjustSlider({idx}, {}, {value:?}f)",
                    kotlin_string_lit(node_id)
                );
            }
            ContractStep::StepBy { node_id, delta } => {
                let _ = writeln!(
                    body,
                    "        stepBy({idx}, {}, {delta})",
                    kotlin_string_lit(node_id)
                );
            }
            ContractStep::SelectChoice { node_id, value } => {
                let kind = app
                    .screens
                    .first()
                    .and_then(|s| find_ast_node(&s.view, node_id))
                    .map(|n| n.kind.as_str())
                    .unwrap_or("select");
                let (item_id, label, opt_idx) = choice_item_info(app, node_id, value);
                let item_id_expr = match item_id {
                    Some(id) => kotlin_string_lit(&id),
                    None => "null".to_string(),
                };
                let _ = writeln!(
                    body,
                    "        selectChoice({idx}, {}, {}, {}, {}, {item_id_expr}, {opt_idx})",
                    kotlin_string_lit(node_id),
                    kotlin_string_lit(kind),
                    kotlin_string_lit(value),
                    kotlin_string_lit(&label)
                );
            }
            ContractStep::ConfirmAlert(node_id) => {
                let _ = writeln!(
                    body,
                    "        confirmAlert({idx}, {})",
                    kotlin_string_lit(node_id)
                );
            }
            ContractStep::DismissOverlay(node_id) => {
                let kind = app
                    .screens
                    .first()
                    .and_then(|s| find_ast_node(&s.view, node_id))
                    .map(|n| n.kind.as_str())
                    .unwrap_or("dialog");
                let _ = writeln!(
                    body,
                    "        dismissOverlay({idx}, {}, {})",
                    kotlin_string_lit(node_id),
                    kotlin_string_lit(kind)
                );
            }
            ContractStep::ExpectNodePropString {
                node_id,
                prop,
                expected,
            } => {
                let _ = writeln!(
                    body,
                    "        expectPropString({idx}, {}, {}, {})",
                    kotlin_string_lit(node_id),
                    kotlin_string_lit(prop),
                    kotlin_string_lit(expected)
                );
            }
            ContractStep::ExpectNodePropBool {
                node_id,
                prop,
                expected,
            } => {
                let _ = writeln!(
                    body,
                    "        expectPropBool({idx}, {}, {}, {expected})",
                    kotlin_string_lit(node_id),
                    kotlin_string_lit(prop)
                );
            }
        }
    }

    let (store_decl, screen_call) = if has_store {
        let ctor = if store_needs_context {
            "RefinelAppStore(ApplicationProvider.getApplicationContext())"
        } else {
            "RefinelAppStore()"
        };
        (
            format!("        val store = {ctor}\n"),
            format!("rule.setContent {{ {first_screen}(__refinelStore = store) }}"),
        )
    } else {
        (
            String::new(),
            format!("rule.setContent {{ {first_screen}() }}"),
        )
    };

    format!(
        r#"package {pkg}

import androidx.activity.ComponentDialog
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.isPopup
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowDialog

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "en-rUS-w800dp-h800dp-mdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ContractHarnessTest {{
    private val composeRule = createComposeRule()

    @get:Rule
    val ruleChain: org.junit.rules.RuleChain = org.junit.rules.RuleChain
        .outerRule(org.junit.rules.TestRule {{ base, _ ->
            object : org.junit.runners.model.Statement() {{
                override fun evaluate() {{
                    java.util.Locale.setDefault(java.util.Locale.US)
                    val app = ApplicationProvider.getApplicationContext<android.app.Application>()
                    val ai = android.content.pm.ActivityInfo().apply {{
                        packageName = app.packageName
                        name = androidx.activity.ComponentActivity::class.java.name
                        theme = android.R.style.Theme_Material_Light_NoActionBar
                    }}
                    org.robolectric.Shadows.shadowOf(app.packageManager).addOrUpdateActivity(ai)
                    base.evaluate()
                }}
            }}
        }})
        .around(composeRule)

    private val rule get() = composeRule

    private fun tagMatcher(id: String): SemanticsMatcher =
        SemanticsMatcher("tag=$id") {{ node ->
            val t = node.config.getOrNull(SemanticsProperties.TestTag)
            t == id || (t != null && t.startsWith("$id#"))
        }}

    private fun hasProgress(): SemanticsMatcher =
        SemanticsMatcher("hasProgressBarRangeInfo") {{ node ->
            node.config.getOrNull(SemanticsProperties.ProgressBarRangeInfo) != null
        }}

    private fun isNodeOrAncestorDisabled(node: SemanticsNode): Boolean {{
        var cur: SemanticsNode? = node
        while (cur != null) {{
            if (cur.config.getOrNull(SemanticsProperties.Disabled) != null) {{
                return true
            }}
            cur = cur.parent
        }}
        return false
    }}

    private fun hasDescendantText(node: SemanticsNode, target: String): Boolean {{
        val texts = node.config.getOrNull(SemanticsProperties.Text)
        if (texts != null && texts.any {{ it.text == target }}) return true
        return node.children.any {{ hasDescendantText(it, target) }}
    }}

    private fun advanceAndIdle(ms: Long = 350L) {{
        rule.mainClock.advanceTimeBy(ms)
        rule.waitForIdle()
    }}

    private fun expectNodeExists(step: Int, id: String) {{
        advanceAndIdle(500L)
        val nodes = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step: expected node '$id' to exist", nodes.isNotEmpty())
    }}

    private fun expectNodeAbsent(step: Int, id: String) {{
        advanceAndIdle(500L)
        val nodes = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step: expected node '$id' to be absent, found ${{nodes.size}}", nodes.isEmpty())
    }}

    private fun tapNode(step: Int, id: String) {{
        rule.waitForIdle()
        val matcher = tagMatcher(id)
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step Tap('$id'): node not found", nodes.isNotEmpty())
        if (!isNodeOrAncestorDisabled(nodes[0])) {{
            if (nodes[0].config.getOrNull(SemanticsActions.OnClick) != null) {{
                rule.onAllNodes(matcher, useUnmergedTree = true)[0].performClick()
            }} else {{
                val clickDesc = rule.onAllNodes(hasAnyAncestor(matcher) and hasClickAction(), useUnmergedTree = true).fetchSemanticsNodes()
                if (clickDesc.isNotEmpty() && !isNodeOrAncestorDisabled(clickDesc[0])) {{
                    rule.onAllNodes(hasAnyAncestor(matcher) and hasClickAction(), useUnmergedTree = true)[0].performClick()
                }}
            }}
        }}
        advanceAndIdle(350L)
    }}

    private fun toggleNode(step: Int, id: String, kind: String) {{
        rule.waitForIdle()
        val matcher = tagMatcher(id)
        if (kind == "toggle") {{
            val toggleMatcher = (matcher or hasAnyAncestor(matcher)) and isToggleable()
            val nodes = rule.onAllNodes(toggleMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("step $step ToggleControl('$id'): toggleable node not found", nodes.isNotEmpty())
            if (!isNodeOrAncestorDisabled(nodes[0])) {{
                rule.onAllNodes(toggleMatcher, useUnmergedTree = true)[0].performClick()
            }}
        }} else if (kind == "disclosure") {{
            val hdrMatcher = hasAnyAncestor(matcher) and hasClickAction()
            val nodes = rule.onAllNodes(hdrMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("step $step ToggleControl('$id'): disclosure header not found", nodes.isNotEmpty())
            if (!isNodeOrAncestorDisabled(nodes[0])) {{
                rule.onAllNodes(hdrMatcher, useUnmergedTree = true)[0].performClick()
            }}
        }} else {{
            val checkboxMatcher = (matcher or hasAnyAncestor(matcher)) and isToggleable()
            val nodes = rule.onAllNodes(checkboxMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("step $step ToggleControl('$id'): checkbox node not found", nodes.isNotEmpty())
            if (!isNodeOrAncestorDisabled(nodes[0])) {{
                rule.onAllNodes(checkboxMatcher, useUnmergedTree = true)[0].performClick()
            }}
        }}
        advanceAndIdle(450L)
    }}

    private fun inputText(step: Int, id: String, value: String) {{
        rule.waitForIdle()
        val tagged = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step InputText('$id'): node not found", tagged.isNotEmpty())
        if (isNodeOrAncestorDisabled(tagged[0])) {{
            return
        }}
        val matcher = (tagMatcher(id) or hasAnyAncestor(tagMatcher(id))) and hasSetTextAction()
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step InputText('$id'): editable node not found", nodes.isNotEmpty())
        if (!isNodeOrAncestorDisabled(nodes[0])) {{
            rule.onAllNodes(matcher, useUnmergedTree = true)[0].performTextReplacement(value)
        }}
        rule.waitForIdle()
    }}

    private fun submitText(step: Int, id: String) {{
        rule.waitForIdle()
        val tagged = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step Submit('$id'): node not found", tagged.isNotEmpty())
        if (isNodeOrAncestorDisabled(tagged[0])) {{
            return
        }}
        val matcher = (tagMatcher(id) or hasAnyAncestor(tagMatcher(id))) and hasSetTextAction()
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step Submit('$id'): editable node not found", nodes.isNotEmpty())
        if (!isNodeOrAncestorDisabled(nodes[0])) {{
            rule.onAllNodes(matcher, useUnmergedTree = true)[0].performImeAction()
        }}
        rule.waitForIdle()
    }}

    private fun adjustSlider(step: Int, id: String, value: Float) {{
        rule.waitForIdle()
        val matcher = (tagMatcher(id) or hasAnyAncestor(tagMatcher(id))) and hasProgress()
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step AdjustSlider('$id'): slider node not found", nodes.isNotEmpty())
        if (!isNodeOrAncestorDisabled(nodes[0])) {{
            rule.onAllNodes(matcher, useUnmergedTree = true)[0].performSemanticsAction(SemanticsActions.SetProgress) {{ fn ->
                fn(value)
            }}
        }}
        rule.waitForIdle()
    }}

    private fun stepBy(step: Int, id: String, delta: Int) {{
        rule.waitForIdle()
        val sym = if (delta >= 0) "+" else "-"
        val btnMatcher = hasAnyAncestor(tagMatcher(id)) and hasClickAction()
        val count = kotlin.math.abs(delta)
        for (i in 0 until count) {{
            val nodes = rule.onAllNodes(btnMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            val matchIdx = nodes.indexOfFirst {{ hasDescendantText(it, sym) }}
            assertTrue("step $step StepBy('$id'): button '$sym' not found", matchIdx >= 0)
            if (!isNodeOrAncestorDisabled(nodes[matchIdx])) {{
                rule.onAllNodes(btnMatcher, useUnmergedTree = true)[matchIdx].performClick()
            }}
            rule.waitForIdle()
        }}
    }}

    private fun selectChoice(step: Int, id: String, kind: String, value: String, label: String, itemId: String?, optIdx: Int) {{
        rule.waitForIdle()
        if (kind == "date-picker") {{
            val dpNodes = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("step $step SelectChoice('$id'): date-picker not found", dpNodes.isNotEmpty())
            if (isNodeOrAncestorDisabled(dpNodes[0])) {{
                return
            }}
            rule.onAllNodes(tagMatcher(id), useUnmergedTree = true)[0].performClick()
            advanceAndIdle(300L)
            // Switch Material3 DatePicker to text-input mode if calendar mode is active.
            val switchMatcher = SemanticsMatcher("switchToInput") {{ node ->
                val cd = node.config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString(" ") ?: ""
                cd.contains("input mode", ignoreCase = true) || cd.contains("text input", ignoreCase = true)
            }}
            val modeBtns = rule.onAllNodes(switchMatcher, useUnmergedTree = false).fetchSemanticsNodes()
            if (modeBtns.isNotEmpty()) {{
                rule.onAllNodes(switchMatcher, useUnmergedTree = false)[0].performClick()
                advanceAndIdle(300L)
            }}
            val parsed = LocalDate.parse(value)
            val mmddyyyy = parsed.format(DateTimeFormatter.ofPattern("MMddyyyy"))
            val inputFields = rule.onAllNodes(hasSetTextAction(), useUnmergedTree = false).fetchSemanticsNodes()
            if (inputFields.isEmpty()) {{
                val cds = rule.onAllNodes(SemanticsMatcher("anyCd") {{
                    it.config.getOrNull(SemanticsProperties.ContentDescription) != null
                }}, useUnmergedTree = false).fetchSemanticsNodes().map {{
                    it.config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString("/")
                }}
                throw AssertionError("step $step SelectChoice('$id'): date input field not found in DatePickerDialog (modeBtns=${{modeBtns.size}}, cds=$cds)")
            }}
            rule.onAllNodes(hasSetTextAction(), useUnmergedTree = false)[0].performTextReplacement(mmddyyyy)
            rule.waitForIdle()
            rule.onNodeWithText("OK", useUnmergedTree = true).performClick()
            advanceAndIdle(350L)
            return
        }}
        if (kind == "select") {{
            val nodes = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("step $step SelectChoice('$id'): select node not found", nodes.isNotEmpty())
            if (isNodeOrAncestorDisabled(nodes[0])) {{
                return
            }}
            rule.onAllNodes(tagMatcher(id), useUnmergedTree = true)[0].performClick()
            advanceAndIdle(300L)
            if (itemId != null) {{
                val optNodes = rule.onAllNodes(tagMatcher(itemId), useUnmergedTree = true).fetchSemanticsNodes()
                if (optNodes.isNotEmpty()) {{
                    if (!isNodeOrAncestorDisabled(optNodes[0])) {{
                        rule.onAllNodes(tagMatcher(itemId), useUnmergedTree = true)[0].performClick()
                    }}
                    advanceAndIdle(300L)
                    return
                }}
            }}
            val popupMatcher = hasAnyAncestor(isPopup()) and hasClickAction()
            val popupNodes = rule.onAllNodes(popupMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            val idx = popupNodes.indexOfFirst {{ hasDescendantText(it, label) || hasDescendantText(it, value) }}.let {{ if (it >= 0) it else optIdx }}
            assertTrue("step $step SelectChoice('$id'): popup option '$label' not found", idx >= 0 && idx < popupNodes.size)
            if (!isNodeOrAncestorDisabled(popupNodes[idx])) {{
                rule.onAllNodes(popupMatcher, useUnmergedTree = true)[idx].performClick()
            }}
            advanceAndIdle(300L)
            return
        }}
        if (itemId != null) {{
            val itemNodes = rule.onAllNodes(tagMatcher(itemId), useUnmergedTree = true).fetchSemanticsNodes()
            if (itemNodes.isNotEmpty()) {{
                if (!isNodeOrAncestorDisabled(itemNodes[0])) {{
                    rule.onAllNodes(tagMatcher(itemId), useUnmergedTree = true)[0].performClick()
                }}
                advanceAndIdle(350L)
                return
            }}
        }}
        val childMatcher = hasAnyAncestor(tagMatcher(id)) and hasClickAction()
        val children = rule.onAllNodes(childMatcher, useUnmergedTree = true).fetchSemanticsNodes()
        val idx = children.indexOfFirst {{ hasDescendantText(it, label) || hasDescendantText(it, value) }}.let {{ if (it >= 0) it else optIdx }}
        assertTrue("step $step SelectChoice('$id'): option '$label' not found (count=${{children.size}})", idx >= 0 && idx < children.size)
        if (!isNodeOrAncestorDisabled(children[idx])) {{
            rule.onAllNodes(childMatcher, useUnmergedTree = true)[idx].performClick()
        }}
        advanceAndIdle(350L)
    }}

    private fun confirmAlert(step: Int, id: String) {{
        advanceAndIdle(300L)
        val matcher = hasAnyAncestor(tagMatcher(id)) and hasClickAction()
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step ConfirmAlert('$id'): alert confirm button not found", nodes.isNotEmpty())
        val confirmIdx = nodes.lastIndex
        if (!isNodeOrAncestorDisabled(nodes[confirmIdx])) {{
            rule.onAllNodes(matcher, useUnmergedTree = true)[confirmIdx].performClick()
        }}
        advanceAndIdle(400L)
    }}

    private fun dismissOverlay(step: Int, id: String, kind: String) {{
        advanceAndIdle(300L)
        if (kind == "alert") {{
            val matcher = hasAnyAncestor(tagMatcher(id)) and hasClickAction()
            val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
            if (nodes.size >= 2 && !isNodeOrAncestorDisabled(nodes[0])) {{
                rule.onAllNodes(matcher, useUnmergedTree = true)[0].performClick()
            }}
            advanceAndIdle(400L)
            return
        }}
        val dialog = ShadowDialog.getLatestDialog()
        if (dialog != null && dialog.isShowing) {{
            rule.runOnUiThread {{
                if (dialog is ComponentDialog) {{
                    dialog.onBackPressedDispatcher.onBackPressed()
                }} else {{
                    dialog.cancel()
                }}
            }}
            advanceAndIdle(450L)
            return
        }}
        val dismissNodes = rule.onAllNodes(
            SemanticsMatcher("hasDismissAction") {{ node ->
                node.config.getOrNull(SemanticsActions.Dismiss) != null
            }},
            useUnmergedTree = true,
        ).fetchSemanticsNodes()
        if (dismissNodes.isNotEmpty()) {{
            rule.onAllNodes(
                SemanticsMatcher("hasDismissAction") {{ node ->
                    node.config.getOrNull(SemanticsActions.Dismiss) != null
                }},
                useUnmergedTree = true,
            )[0].performSemanticsAction(SemanticsActions.Dismiss)
            advanceAndIdle(450L)
            return
        }}
        val scrimNodes = rule.onAllNodes(
            SemanticsMatcher("scrimDismiss") {{ node ->
                val cd = node.config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString(" ") ?: ""
                node.config.getOrNull(SemanticsActions.OnClick) != null &&
                    (cd.contains("close sheet", ignoreCase = true) || cd.contains("dismiss", ignoreCase = true))
            }},
            useUnmergedTree = true,
        ).fetchSemanticsNodes()
        if (scrimNodes.isNotEmpty()) {{
            rule.onAllNodes(
                SemanticsMatcher("scrimDismiss") {{ node ->
                    val cd = node.config.getOrNull(SemanticsProperties.ContentDescription)?.joinToString(" ") ?: ""
                    node.config.getOrNull(SemanticsActions.OnClick) != null &&
                        (cd.contains("close sheet", ignoreCase = true) || cd.contains("dismiss", ignoreCase = true))
                }},
                useUnmergedTree = true,
            )[0].performClick()
            advanceAndIdle(450L)
            return
        }}
        rule.runOnUiThread {{
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        }}
        throw AssertionError("step $step DismissOverlay('$id'): no active dialog/sheet or dismiss action")
    }}

    private fun expectPropString(step: Int, id: String, prop: String, expected: String) {{
        rule.waitForIdle()
        val nodes = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step ExpectNodePropString('$id', '$prop'): node not found", nodes.isNotEmpty())
        val texts = nodes[0].config.getOrNull(SemanticsProperties.Text)?.joinToString("") {{ it.text }}
            ?: nodes[0].config.getOrNull(SemanticsProperties.EditableText)?.text
            ?: ""
        assertEquals("step $step ExpectNodePropString('$id', '$prop')", expected, texts)
    }}

    private fun expectPropBool(step: Int, id: String, prop: String, expected: Boolean) {{
        rule.waitForIdle()
        val nodes = rule.onAllNodes(tagMatcher(id), useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("step $step ExpectNodePropBool('$id', '$prop'): node not found", nodes.isNotEmpty())
        if (prop == "disabled") {{
            assertEquals("step $step ExpectNodePropBool('$id', 'disabled')", expected, isNodeOrAncestorDisabled(nodes[0]))
            return
        }}
        throw AssertionError("step $step ExpectNodePropBool('$id', '$prop'): unsupported prop")
    }}

    @Test
    fun nativeGraphicsMeasuresRealTextWidth() {{
        rule.setContent {{
            androidx.compose.material3.Text(
                "Hello",
                fontSize = androidx.compose.ui.unit.TextUnit(
                    16f,
                    androidx.compose.ui.unit.TextUnitType.Sp,
                ),
            )
        }}
        rule.waitForIdle()
        val width = rule.onNodeWithText("Hello").fetchSemanticsNode().boundsInRoot.width
        assertTrue(
            "expected Robolectric NATIVE graphics to measure real font width > 20px, got $width",
            width > 20f,
        )
    }}

    @Test
    fun runContract() {{
{store_decl}        {screen_call}
        rule.waitForIdle()
{body}    }}
}}
"#
    )
}

#[allow(dead_code)]
pub fn run_compose_contract(
    label: &str,
    app: &App,
    files: &BTreeMap<String, String>,
    steps: &[ContractStep],
) {
    if steps.is_empty() {
        return;
    }
    let Some(pool) = worker_pool() else {
        if allow_skip_native_tests() {
            return;
        }
        panic!(
            "Compose Robolectric pool unavailable for '{label}' (set REFINEL_ALLOW_SKIP_NATIVE_TESTS=1 to skip explicitly)"
        );
    };
    let id = BUNDLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pkg_leaf = format!("run_{}_{}", std::process::id(), id);
    let pkg = format!("refinel.contract.{pkg_leaf}");
    let test_fqcn = format!("{pkg}.ContractHarnessTest");
    let tmp_dir = std::env::temp_dir().join(format!(
        "refinel_compose_contract_{}_{}",
        std::process::id(),
        id
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let src_dir = tmp_dir.join("src");
    std::fs::create_dir_all(&src_dir).expect("create compose contract src dir");

    let mut kt_paths = Vec::new();
    for (name, content) in files {
        if name.ends_with(".kt") {
            let p = src_dir.join(name);
            let wrapped = prepend_kotlin_package(content, &pkg);
            std::fs::write(&p, wrapped).expect("write generated kt contract file");
            kt_paths.push(p);
        }
    }
    let test_src = generate_compose_contract_test(&pkg, app, files, steps);
    let test_path = src_dir.join("ContractHarnessTest.kt");
    std::fs::write(&test_path, &test_src).expect("write ContractHarnessTest.kt");
    kt_paths.push(test_path);

    let (slot_idx, mut slot) = acquire_slot(pool);
    if slot.is_none() {
        *slot = Some(spawn_worker(&pool.config, slot_idx));
    }
    let slot_classes_dir = slot
        .as_ref()
        .expect("worker initialized")
        .slot_classes_dir
        .clone();
    let mut req = format!(
        "RUN_CONTRACT\t{}\t{test_fqcn}",
        slot_classes_dir.to_string_lossy()
    );
    for p in &kt_paths {
        req.push('\t');
        req.push_str(&p.to_string_lossy());
    }
    req.push('\n');

    let result = send_on_slot(&mut slot, &req);
    let _ = std::fs::remove_dir_all(slot_classes_dir.join("refinel/contract").join(&pkg_leaf));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    match result {
        Ok((code, _)) if code == "0" => {}
        Ok((code, diag)) => {
            panic!(
                "Compose Robolectric contract '{label}' failed (code {code}):\n{}\n--- TEST HARNESS ---\n{test_src}",
                diag.trim()
            );
        }
        Err(err) => {
            panic!("Compose Robolectric contract '{label}' worker error: {err}");
        }
    }
}

/// Compiles a batch of already-packaged Kotlin sources with a single
/// `K2JVMCompiler` invocation and runs the given JUnit/Robolectric test class,
/// returning the test stdout on success.
#[allow(dead_code)]
pub fn try_run_compose_parity_batch(
    sources: &[(String, String)],
    test_fqcn: &str,
    test_src: &str,
    label: &str,
) -> Option<Result<String, String>> {
    let pool = worker_pool()?;
    let id = BUNDLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = std::env::temp_dir().join(format!(
        "refinel_compose_parity_{}_{}",
        std::process::id(),
        id
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let src_dir = tmp_dir.join("src");
    std::fs::create_dir_all(&src_dir).expect("create compose parity src dir");

    // Reused worker JVMs keep previously loaded classes in their classloaders,
    // so every parity batch gets a unique package namespace (including its
    // generated case classes and sealed route hierarchy).
    let ns = format!("refinel.parity.b{id}.");
    let rewrite_ns = |text: &str| text.replace("refinel.parity.", &ns);
    let mut kt_paths = Vec::new();
    for (rel, content) in sources {
        let p = src_dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create compose parity source parent");
        }
        std::fs::write(&p, rewrite_ns(content)).expect("write compose parity source");
        kt_paths.push(p);
    }
    let (pkg, simple) = test_fqcn
        .rsplit_once('.')
        .unwrap_or(("refinel.parity.batch", test_fqcn));
    let unique_simple = format!("{simple}_{}_{}", std::process::id(), id);
    let unique_fqcn = format!("{}.{unique_simple}", rewrite_ns(pkg));
    let owned_test_src = rewrite_ns(test_src).replace(simple, &unique_simple);
    let test_path = src_dir.join("ParityHarnessTest.kt");
    std::fs::write(&test_path, &owned_test_src).expect("write ParityHarnessTest.kt");
    kt_paths.push(test_path);

    let (slot_idx, mut slot) = acquire_slot(pool);
    if slot.is_none() {
        *slot = Some(spawn_worker(&pool.config, slot_idx));
    }
    let slot_classes_dir = slot
        .as_ref()
        .expect("worker initialized")
        .slot_classes_dir
        .clone();
    let mut req = format!(
        "RUN_CONTRACT\t{}\t{}",
        slot_classes_dir.to_string_lossy(),
        unique_fqcn
    );
    for p in &kt_paths {
        req.push('\t');
        req.push_str(&p.to_string_lossy());
    }
    req.push('\n');

    let result = send_on_slot(&mut slot, &req);
    let _ = std::fs::remove_dir_all(slot_classes_dir.join("refinel/parity"));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    match result {
        Ok((code, diag)) if code == "0" => Some(Ok(diag)),
        Ok((code, diag)) => Some(Err(format!(
            "Compose parity batch '{label}' failed (code {code}):\n{}\n--- TEST HARNESS ---\n{owned_test_src}",
            diag.trim()
        ))),
        Err(err) => Some(Err(format!(
            "Compose parity batch '{label}' worker error: {err}"
        ))),
    }
}
