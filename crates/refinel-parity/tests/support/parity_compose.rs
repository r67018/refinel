use refinel_codegen::compile_compose;
use refinel_core::ast::{App, ValueType, ViewKind, ViewNode};
use refinel_core::stmt_contains_any_capability;
use refinel_parity::{LayoutApp, TraceApp, TraceStep};
use std::fmt::Write as _;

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

fn kotlin_format(pkg: &str, ty: &ValueType, expr: &str) -> String {
    match ty {
        ValueType::Int => format!("{pkg}.RefinelRuntime.intToText({expr})"),
        ValueType::Float => format!("{pkg}.RefinelRuntime.floatToText({expr})"),
        ValueType::Bool => format!("{pkg}.RefinelRuntime.boolToText({expr})"),
        ValueType::String => expr.to_string(),
        ValueType::List(inner) => {
            let item = kotlin_format(pkg, inner, "it");
            format!("(\"[\" + ({expr}).joinToString(\", \") {{ {item} }} + \"]\")")
        }
        ValueType::Option(inner) => {
            let item = kotlin_format(pkg, inner, "it");
            format!("(({expr})?.let {{ \"some(\" + {item} + \")\" }} ?: \"none\")")
        }
        ValueType::Unit => "\"\"".to_string(),
        _ => format!("({expr}).toString()"),
    }
}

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

fn patch_compose_storage_get(src: &str) -> String {
    let marker = "    suspend fun get(context: Context, key: String): RefinelOption<String> {\n";
    let Some(start) = src.find(marker) else {
        return src.to_string();
    };
    let body_start = start + marker.len();
    let Some(rel_end) = src[body_start..].find("\n    }\n") else {
        return src.to_string();
    };
    let end = body_start + rel_end + "\n    }\n".len();
    let replacement = "    suspend fun get(context: Context, key: String): RefinelOption<String> {\n        repeat(3) { androidx.compose.runtime.withFrameNanos { it } }\n        return RefinelOption.Some(\"value-from-capability\")\n    }\n";
    let mut out = String::with_capacity(src.len() + replacement.len());
    out.push_str(&src[..start]);
    out.push_str(replacement);
    out.push_str(&src[end..]);
    out
}

fn collect_text_ids(node: &ViewNode, out: &mut Vec<String>) {
    if node.kind == ViewKind::Text
        && let Some(id) = &node.id
        && node.prop("value").is_some()
        && !out.contains(id)
    {
        out.push(id.clone());
    }
    for child in &node.children {
        collect_text_ids(child, out);
    }
}

fn app_text_ids(app: &App) -> Vec<String> {
    let mut out = Vec::new();
    for screen in &app.screens {
        collect_text_ids(&screen.view, &mut out);
    }
    out
}

fn kotlin_active_screen_fn(app: &App, idx: usize) -> String {
    let pkg = format!("refinel.parity.case{idx}");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "private fun __activeScreen{idx}(store: {pkg}.RefinelAppStore): String {{"
    );
    out.push_str("    val route = store.routeStack.last().route\n");
    out.push_str("    return when (route) {\n");
    for screen in &app.screens {
        let variant = pascal_case(&screen.name);
        if screen.params.is_empty() {
            let _ = writeln!(
                out,
                "        {pkg}.RefinelRoute.{variant} -> {}",
                kotlin_string_lit(&screen.name)
            );
        } else {
            let _ = writeln!(
                out,
                "        is {pkg}.RefinelRoute.{variant} -> {}",
                kotlin_string_lit(&screen.name)
            );
        }
    }
    out.push_str("        else -> \"\"\n    }\n}\n");
    out
}

fn kotlin_state_fn(app: &App, idx: usize) -> String {
    let pkg = format!("refinel.parity.case{idx}");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "private fun __state{idx}(store: {pkg}.RefinelAppStore): Map<String, String> {{"
    );
    out.push_str("    val out = sortedMapOf<String, String>()\n");
    for st in &app.states {
        let expr = kotlin_format(
            &pkg,
            &st.ty,
            &format!("store.{}State.value", kotlin_ident(&st.name)),
        );
        let _ = writeln!(out, "    out[{}] = {expr}", kotlin_string_lit(&st.name));
    }
    for d in &app.derived {
        let expr = kotlin_format(&pkg, &d.ty, &format!("store.{}", kotlin_ident(&d.name)));
        let _ = writeln!(out, "    out[{}] = {expr}", kotlin_string_lit(&d.name));
    }
    out.push_str("    return out\n}\n");
    out
}

fn kotlin_async_log_fn(app: &App, idx: usize) -> String {
    let pkg = format!("refinel.parity.case{idx}");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "private fun __asyncLog{idx}(store: {pkg}.RefinelAppStore): JSONArray {{"
    );
    let has_log = app
        .states
        .iter()
        .any(|s| s.name == "async_log" && matches!(s.ty, ValueType::String));
    out.push_str("    val arr = JSONArray()\n");
    if has_log {
        let _ = writeln!(
            out,
            "    val raw = store.{}State.value",
            kotlin_ident("async_log")
        );
        out.push_str("    if (raw.isNotEmpty()) raw.split(\";\").filter { it.isNotEmpty() }.forEach { arr.put(it) }\n");
    } else {
        out.push_str("    store.hashCode()\n");
    }
    out.push_str("    return arr\n}\n");
    out
}

fn kotlin_snapshot_fn(app: &App, idx: usize, text_ids: &[String]) -> String {
    let pkg = format!("refinel.parity.case{idx}");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "private fun __snapshot{idx}(rule: ComposeContentTestRule, step: Int, store: {pkg}.RefinelAppStore): JSONObject {{"
    );
    out.push_str("    rule.waitForIdle()\n");
    out.push_str("    val root = rule.onRoot(useUnmergedTree = false).fetchSemanticsNode()\n");
    out.push_str("    val ids = sortedSetOf<String>()\n");
    out.push_str("    val texts = sortedMapOf<String, String>()\n");
    let ids_list = text_ids
        .iter()
        .map(|s| kotlin_string_lit(s))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        "    __collectSemantics(root, ids, texts, setOf({ids_list}))"
    );
    out.push_str("    val stateObj = JSONObject()\n");
    let _ = writeln!(
        out,
        "    for ((k, v) in __state{idx}(store)) stateObj.put(k, v)"
    );
    out.push_str("    val textsObj = JSONObject()\n");
    out.push_str("    for ((k, v) in texts) textsObj.put(k, v)\n");
    out.push_str("    val obj = JSONObject()\n");
    out.push_str("    obj.put(\"step\", step)\n");
    let _ = writeln!(
        out,
        "    obj.put(\"active_screen\", __activeScreen{idx}(store))"
    );
    out.push_str("    obj.put(\"can_go_back\", store.canGoBack)\n");
    out.push_str("    obj.put(\"state\", stateObj)\n");
    out.push_str("    obj.put(\"visible_ids\", JSONArray(ids.toList()))\n");
    out.push_str("    obj.put(\"texts\", textsObj)\n");
    let _ = writeln!(out, "    obj.put(\"async_log\", __asyncLog{idx}(store))");
    out.push_str("    return obj\n}\n");
    let _ = app;
    out
}

pub fn build_compose_parity_sources(
    cases: &[TraceApp],
    apps: &[App],
) -> Result<(Vec<(String, String)>, String), String> {
    let mut sources: Vec<(String, String)> = Vec::new();
    let mut test = String::new();
    test.push_str("package refinel.parity.batch\n\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsActions\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsNode\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsProperties\n");
    test.push_str("import androidx.compose.ui.semantics.getOrNull\n");
    test.push_str("import androidx.compose.ui.test.SemanticsMatcher\n");
    test.push_str("import androidx.compose.ui.test.hasAnyAncestor\n");
    test.push_str("import androidx.compose.ui.test.hasClickAction\n");
    test.push_str("import androidx.compose.ui.test.hasSetTextAction\n");
    test.push_str("import androidx.compose.ui.test.hasTestTag\n");
    test.push_str("import androidx.compose.ui.test.junit4.ComposeContentTestRule\n");
    test.push_str("import androidx.compose.ui.test.junit4.createComposeRule\n");
    test.push_str("import androidx.compose.ui.test.onRoot\n");
    test.push_str("import androidx.compose.ui.test.performClick\n");
    test.push_str("import androidx.compose.ui.test.performTextReplacement\n");
    test.push_str("import androidx.compose.foundation.layout.Box\n");
    test.push_str("import androidx.compose.foundation.layout.requiredSize\n");
    test.push_str("import androidx.compose.ui.Modifier\n");
    test.push_str("import androidx.compose.ui.platform.testTag\n");
    test.push_str("import androidx.compose.ui.unit.dp\n");
    test.push_str("import androidx.test.core.app.ApplicationProvider\n");
    test.push_str("import org.json.JSONArray\n");
    test.push_str("import org.json.JSONObject\n");
    test.push_str("import org.junit.Assert.assertTrue\n");
    test.push_str("import org.junit.Rule\n");
    test.push_str("import org.junit.Test\n");
    test.push_str("import org.junit.runner.RunWith\n");
    test.push_str("import org.robolectric.RobolectricTestRunner\n");
    test.push_str("import org.robolectric.annotation.Config\n");
    test.push_str("import org.robolectric.annotation.GraphicsMode\n\n");
    test.push_str("@RunWith(RobolectricTestRunner::class)\n");
    test.push_str("@Config(sdk = [34], qualifiers = \"en-rUS-w800dp-h800dp-mdpi\")\n");
    test.push_str("@GraphicsMode(GraphicsMode.Mode.NATIVE)\n");
    test.push_str("class ParityHarnessTest {\n");
    test.push_str("    @get:Rule\n    val rule = createComposeRule()\n\n");
    test.push_str(r#"    private fun __collectSemantics(
        node: SemanticsNode,
        ids: MutableSet<String>,
        texts: MutableMap<String, String>,
        wantTexts: Set<String>,
    ) {
        val tag = node.config.getOrNull(SemanticsProperties.TestTag)
        if (tag != null) {
            ids.add(tag)
            if (tag in wantTexts) {
                val t = node.config.getOrNull(SemanticsProperties.Text)?.joinToString("") { it.text }
                    ?: node.config.getOrNull(SemanticsProperties.EditableText)?.text
                if (t != null) texts[tag] = t
            }
        }
        for (child in node.children) {
            __collectSemantics(child, ids, texts, wantTexts)
        }
    }

    private fun __settleFrames() {
        repeat(6) {
            rule.mainClock.advanceTimeByFrame()
            rule.waitForIdle()
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            rule.waitForIdle()
        }
    }

    private fun __tap(id: String) {
        val matcher = hasTestTag(id)
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("Tap('$id'): node not found", nodes.isNotEmpty())
        if (nodes[0].config.getOrNull(SemanticsActions.OnClick) != null) {
            rule.onAllNodes(matcher, useUnmergedTree = true)[0].performClick()
        } else {
            val clickMatcher = (matcher or hasAnyAncestor(matcher)) and hasClickAction()
            val clickNodes = rule.onAllNodes(clickMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("Tap('$id'): clickable node not found", clickNodes.isNotEmpty())
            rule.onAllNodes(clickMatcher, useUnmergedTree = true)[0].performClick()
        }
        __settleFrames()
    }

    private fun __inputText(id: String, value: String) {
        val tagged = hasTestTag(id)
        val matcher = (tagged or hasAnyAncestor(tagged)) and hasSetTextAction()
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("InputText('$id'): editable node not found", nodes.isNotEmpty())
        rule.onAllNodes(matcher, useUnmergedTree = true)[0].performTextReplacement(value)
        __settleFrames()
    }

    private fun __toggle(id: String) {
        val matcher = hasTestTag(id)
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("ToggleControl('$id'): node not found", nodes.isNotEmpty())
        if (nodes[0].config.getOrNull(SemanticsActions.OnClick) != null) {
            rule.onAllNodes(matcher, useUnmergedTree = true)[0].performClick()
        } else {
            val clickMatcher = (matcher or hasAnyAncestor(matcher)) and hasClickAction()
            val clickNodes = rule.onAllNodes(clickMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("ToggleControl('$id'): clickable node not found", clickNodes.isNotEmpty())
            rule.onAllNodes(clickMatcher, useUnmergedTree = true)[0].performClick()
        }
        __settleFrames()
    }

    private fun __advance(ms: Long) {
        rule.mainClock.advanceTimeBy(ms)
        __settleFrames()
    }
"#);
    for (idx, (case, app)) in cases.iter().zip(apps.iter()).enumerate() {
        let pkg = format!("refinel.parity.case{idx}");
        let bundle = compile_compose(app)
            .map_err(|e| format!("compile_compose failed for {}: {e}", case.name))?;
        for (name, content) in &bundle.files {
            let mut content = content.clone();
            if app.capabilities.iter().any(|c| c.name == "storage/get") {
                content = patch_compose_storage_get(&content);
            }
            let wrapped = prepend_kotlin_package(&content, &pkg);
            sources.push((format!("case{idx}/{name}"), wrapped));
        }
        let text_ids = app_text_ids(app);
        test.push_str(&kotlin_active_screen_fn(app, idx));
        test.push_str(&kotlin_state_fn(app, idx));
        test.push_str(&kotlin_async_log_fn(app, idx));
        test.push_str(&kotlin_snapshot_fn(app, idx, &text_ids));
        test.push_str(&format!("    @Test\n    fun case{idx}() {{\n"));
        test.push_str("        rule.mainClock.autoAdvance = false\n");
        let needs_context = app
            .actions
            .iter()
            .any(|a| stmt_contains_any_capability(&a.body));
        let ctor = if needs_context {
            format!("{pkg}.RefinelAppStore(ApplicationProvider.getApplicationContext())")
        } else {
            format!("{pkg}.RefinelAppStore()")
        };
        let _ = writeln!(test, "        val store = {ctor}");
        let _ = writeln!(
            test,
            "        rule.setContent {{ {pkg}.{}Content(store) }}",
            pascal_case(&app.name)
        );
        test.push_str("        __settleFrames()\n");
        test.push_str("        val snaps = JSONArray()\n");
        for (step_idx, step) in case.steps.iter().enumerate() {
            match step {
                TraceStep::InspectState => {
                    test.push_str("        __settleFrames()\n");
                }
                TraceStep::Tap { node_id } => {
                    let _ = writeln!(test, "        __tap({})", kotlin_string_lit(node_id));
                }
                TraceStep::ToggleControl { node_id } => {
                    let _ = writeln!(test, "        __toggle({})", kotlin_string_lit(node_id));
                }
                TraceStep::InputText { node_id, value } => {
                    let _ = writeln!(
                        test,
                        "        __inputText({}, {})",
                        kotlin_string_lit(node_id),
                        kotlin_string_lit(value)
                    );
                }
                TraceStep::AdvanceTimeMs { ms } => {
                    let _ = writeln!(test, "        __advance({ms}L)");
                }
            }
            let _ = writeln!(
                test,
                "        snaps.put(__snapshot{idx}(rule, {step_idx}, store))"
            );
        }
        let _ = writeln!(
            test,
            "        println(\"@@CASE:{}:\" + snaps.toString())\n    }}",
            case.name
        );
    }
    test.push_str("}\n");
    Ok((sources, test))
}

fn kotlin_layout_snapshot_fn(app: &App, idx: usize) -> String {
    let pkg = format!("refinel.parity.case{idx}");
    let mut out = String::new();
    let _ = writeln!(
        out,
        "private fun __layoutSnapshot{idx}(rule: ComposeContentTestRule, step: Int, store: {pkg}.RefinelAppStore): JSONObject {{"
    );
    out.push_str("    rule.waitForIdle()\n");
    out.push_str("    val root = rule.onRoot(useUnmergedTree = true).fetchSemanticsNode()\n");
    out.push_str("    val anchor = rule.onAllNodes(hasTestTag(\"__viewport_anchor\"), useUnmergedTree = true)[0].fetchSemanticsNode().boundsInRoot\n");
    out.push_str("    val rectsObj = JSONObject()\n");
    out.push_str("    __collectLayoutRects(root, rectsObj, anchor.left, anchor.top)\n");
    out.push_str("    val stateObj = JSONObject()\n");
    let _ = writeln!(
        out,
        "    for ((k, v) in __state{idx}(store)) stateObj.put(k, v)"
    );
    out.push_str("    val obj = JSONObject()\n");
    out.push_str("    obj.put(\"step\", step)\n");
    out.push_str("    obj.put(\"state\", stateObj)\n");
    out.push_str("    obj.put(\"rects\", rectsObj)\n");
    out.push_str("    return obj\n}\n");
    let _ = app;
    out
}

pub fn build_compose_layout_sources(
    cases: &[LayoutApp],
    apps: &[App],
    viewport_width: f64,
    viewport_height: f64,
) -> Result<(Vec<(String, String)>, String), String> {
    let font_path =
        std::env::temp_dir().join(format!("refinel_layout_ahem_{}.ttf", std::process::id()));
    std::fs::write(&font_path, refinel_parity::ahem_font::ahem_ttf_bytes())
        .map_err(|e| format!("write RefinelAhem.ttf: {e}"))?;
    let mut sources: Vec<(String, String)> = Vec::new();
    let mut test = String::new();
    test.push_str("package refinel.parity.layoutbatch\n\n");
    test.push_str("import android.graphics.Typeface\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsActions\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsNode\n");
    test.push_str("import androidx.compose.ui.semantics.SemanticsProperties\n");
    test.push_str("import androidx.compose.ui.semantics.getOrNull\n");
    test.push_str("import androidx.compose.ui.test.SemanticsMatcher\n");
    test.push_str("import androidx.compose.ui.test.hasAnyAncestor\n");
    test.push_str("import androidx.compose.ui.test.hasClickAction\n");
    test.push_str("import androidx.compose.ui.test.hasSetTextAction\n");
    test.push_str("import androidx.compose.ui.test.hasTestTag\n");
    test.push_str("import androidx.compose.ui.test.junit4.ComposeContentTestRule\n");
    test.push_str("import androidx.compose.ui.test.junit4.createComposeRule\n");
    test.push_str("import androidx.compose.ui.test.onRoot\n");
    test.push_str("import androidx.compose.ui.test.performClick\n");
    test.push_str("import androidx.compose.ui.test.performTextReplacement\n");
    test.push_str("import androidx.compose.foundation.layout.Box\n");
    test.push_str("import androidx.compose.foundation.layout.requiredSize\n");
    test.push_str("import androidx.compose.ui.Modifier\n");
    test.push_str("import androidx.compose.ui.platform.testTag\n");
    test.push_str("import androidx.compose.ui.unit.dp\n");
    test.push_str("import androidx.test.core.app.ApplicationProvider\n");
    test.push_str("import org.json.JSONArray\n");
    test.push_str("import org.json.JSONObject\n");
    test.push_str("import org.junit.Assert.assertTrue\n");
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
    test.push_str("class LayoutParityHarnessTest {\n");
    test.push_str("    @get:Rule\n    val rule = createComposeRule()\n\n");
    let _ = writeln!(
        test,
        "    private val __ahemPath = {}",
        kotlin_string_lit(&font_path.to_string_lossy())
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
        if (node.config.isClearingSemantics) return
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
        repeat(6) {
            rule.mainClock.advanceTimeByFrame()
            rule.waitForIdle()
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            rule.waitForIdle()
        }
    }

    private fun __tap(id: String) {
        val matcher = hasTestTag(id)
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("Tap('$id'): node not found", nodes.isNotEmpty())
        if (nodes[0].config.getOrNull(SemanticsActions.OnClick) != null) {
            rule.onAllNodes(matcher, useUnmergedTree = true)[0].performClick()
        } else {
            val clickMatcher = (matcher or hasAnyAncestor(matcher)) and hasClickAction()
            val clickNodes = rule.onAllNodes(clickMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("Tap('$id'): clickable node not found", clickNodes.isNotEmpty())
            rule.onAllNodes(clickMatcher, useUnmergedTree = true)[0].performClick()
        }
        __settleFrames()
    }

    private fun __toggle(id: String) {
        val matcher = hasTestTag(id)
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("ToggleControl('$id'): node not found", nodes.isNotEmpty())
        if (nodes[0].config.getOrNull(SemanticsActions.OnClick) != null) {
            rule.onAllNodes(matcher, useUnmergedTree = true)[0].performClick()
        } else {
            val clickMatcher = (matcher or hasAnyAncestor(matcher)) and hasClickAction()
            val clickNodes = rule.onAllNodes(clickMatcher, useUnmergedTree = true).fetchSemanticsNodes()
            assertTrue("ToggleControl('$id'): clickable node not found", clickNodes.isNotEmpty())
            rule.onAllNodes(clickMatcher, useUnmergedTree = true)[0].performClick()
        }
        __settleFrames()
    }

    private fun __inputText(id: String, value: String) {
        val tagged = hasTestTag(id)
        val matcher = (tagged or hasAnyAncestor(tagged)) and hasSetTextAction()
        val nodes = rule.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes()
        assertTrue("InputText('$id'): editable node not found", nodes.isNotEmpty())
        rule.onAllNodes(matcher, useUnmergedTree = true)[0].performTextReplacement(value)
        __settleFrames()
    }

    private fun __advance(ms: Long) {
        rule.mainClock.advanceTimeBy(ms)
        __settleFrames()
    }
"#);
    for (idx, (case, app)) in cases.iter().zip(apps.iter()).enumerate() {
        let pkg = format!("refinel.parity.case{idx}");
        let bundle = compile_compose(app)
            .map_err(|e| format!("compile_compose failed for {}: {e}", case.name))?;
        for (name, content) in &bundle.files {
            let mut content = content.clone();
            if app.capabilities.iter().any(|c| c.name == "storage/get") {
                content = patch_compose_storage_get(&content);
            }
            let wrapped = prepend_kotlin_package(&content, &pkg);
            sources.push((format!("case{idx}/{name}"), wrapped));
        }
        test.push_str(&kotlin_active_screen_fn(app, idx));
        test.push_str(&kotlin_state_fn(app, idx));
        test.push_str(&kotlin_layout_snapshot_fn(app, idx));
        test.push_str(&format!("    @Test\n    fun case{idx}() {{\n"));
        test.push_str("        rule.mainClock.autoAdvance = false\n");
        let needs_context = app
            .actions
            .iter()
            .any(|a| stmt_contains_any_capability(&a.body));
        let ctor = if needs_context {
            format!("{pkg}.RefinelAppStore(ApplicationProvider.getApplicationContext())")
        } else {
            format!("{pkg}.RefinelAppStore()")
        };
        let _ = writeln!(test, "        val store = {ctor}");
        let _ = writeln!(
            test,
            "        rule.setContent {{ Box(modifier = Modifier.requiredSize({}.dp, {}.dp).testTag(\"__viewport_anchor\")) {{ {pkg}.{}Content(store) }} }}",
            viewport_width.round() as i64,
            viewport_height.round() as i64,
            pascal_case(&app.name)
        );
        test.push_str("        __settleFrames()\n");
        test.push_str("        val snaps = JSONArray()\n");
        for (step_idx, step) in case.steps.iter().enumerate() {
            match step {
                TraceStep::InspectState => {
                    test.push_str("        __settleFrames()\n");
                }
                TraceStep::Tap { node_id } => {
                    let _ = writeln!(test, "        __tap({})", kotlin_string_lit(node_id));
                }
                TraceStep::ToggleControl { node_id } => {
                    let _ = writeln!(test, "        __toggle({})", kotlin_string_lit(node_id));
                }
                TraceStep::InputText { node_id, value } => {
                    let _ = writeln!(
                        test,
                        "        __inputText({}, {})",
                        kotlin_string_lit(node_id),
                        kotlin_string_lit(value)
                    );
                }
                TraceStep::AdvanceTimeMs { ms } => {
                    let _ = writeln!(test, "        __advance({ms}L)");
                }
            }
            let _ = writeln!(
                test,
                "        snaps.put(__layoutSnapshot{idx}(rule, {step_idx}, store))"
            );
        }
        let _ = writeln!(
            test,
            "        println(\"@@CASE:{}:\" + snaps.toString())\n    }}",
            case.name
        );
    }
    test.push_str("}\n");
    Ok((sources, test))
}
