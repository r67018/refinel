@file:OptIn(ExperimentalSerializationApi::class)

package dev.refinel.devkit.protocol

import kotlinx.serialization.EncodeDefault
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonClassDiscriminator
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonEncoder
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import java.util.Locale
import kotlin.math.roundToInt

/** Shared JSON codec matching `refinel-server` v7 wire format 100%. */
val RefinelJson: Json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
    explicitNulls = true
    classDiscriminator = "type"
}

// MARK: - Runtime Values

@Serializable(with = RuntimeValueSerializer::class)
sealed interface RuntimeValue {
    data class IntVal(val value: Long) : RuntimeValue
    data class FloatVal(val value: Double) : RuntimeValue
    data class BoolVal(val value: Boolean) : RuntimeValue
    data class StringVal(val value: String) : RuntimeValue
    data object UnitVal : RuntimeValue
    data class ListVal(val value: List<RuntimeValue>) : RuntimeValue
    data class RecordVal(
        val typeName: String,
        val fields: Map<String, RuntimeValue>,
    ) : RuntimeValue
    data class EnumVal(
        val enumName: String,
        val variant: String,
        val payload: RuntimeValue? = null,
    ) : RuntimeValue
    data class OptionVal(val value: RuntimeValue? = null) : RuntimeValue
    data class ResultVal(
        val ok: Boolean,
        val value: RuntimeValue,
    ) : RuntimeValue

    val stringValue: String?
        get() = when (this) {
            is StringVal -> value
            is IntVal -> value.toString()
            is FloatVal -> value.toString()
            is BoolVal -> value.toString()
            UnitVal,
            is ListVal,
            is RecordVal,
            is EnumVal,
            is OptionVal,
            is ResultVal -> null
        }

    val displayString: String
        get() = when (this) {
            is IntVal -> value.toString()
            is FloatVal -> if (value % 1.0 == 0.0) value.toLong().toString() else String.format(Locale.US, "%.2f", value)
            is BoolVal -> if (value) "true" else "false"
            is StringVal -> "\"$value\""
            UnitVal -> "()"
            is ListVal -> value.joinToString(prefix = "[", postfix = "]", separator = ", ") { it.displayString }
            is RecordVal -> {
                val parts = fields.entries
                    .sortedBy { it.key }
                    .joinToString(separator = ", ") { (k, v) -> "$k: ${v.displayString}" }
                "$typeName($parts)"
            }
            is EnumVal -> if (payload != null) {
                "$enumName/$variant(${payload.displayString})"
            } else {
                "$enumName/$variant"
            }
            is OptionVal -> if (value != null) "some(${value.displayString})" else "none"
            is ResultVal -> if (ok) "ok(${value.displayString})" else "err(${value.displayString})"
        }
}

object RuntimeValueSerializer : KSerializer<RuntimeValue> {
    override val descriptor: SerialDescriptor =
        buildClassSerialDescriptor("dev.refinel.devkit.protocol.RuntimeValue")

    override fun serialize(encoder: Encoder, value: RuntimeValue) {
        val jsonEncoder = encoder as? JsonEncoder
            ?: throw SerializationException("RuntimeValueSerializer can only be used with JSON")
        jsonEncoder.encodeJsonElement(toJsonElement(value))
    }

    override fun deserialize(decoder: Decoder): RuntimeValue {
        val jsonDecoder = decoder as? JsonDecoder
            ?: throw SerializationException("RuntimeValueSerializer can only be used with JSON")
        return fromJsonElement(jsonDecoder.decodeJsonElement())
    }

    private fun toJsonElement(value: RuntimeValue): JsonObject = when (value) {
        is RuntimeValue.IntVal -> buildJsonObject {
            put("type", "int")
            put("value", value.value)
        }
        is RuntimeValue.FloatVal -> buildJsonObject {
            put("type", "float")
            put("value", value.value)
        }
        is RuntimeValue.BoolVal -> buildJsonObject {
            put("type", "bool")
            put("value", value.value)
        }
        is RuntimeValue.StringVal -> buildJsonObject {
            put("type", "string")
            put("value", value.value)
        }
        RuntimeValue.UnitVal -> buildJsonObject {
            put("type", "unit")
        }
        is RuntimeValue.ListVal -> buildJsonObject {
            put("type", "list")
            put(
                "value",
                buildJsonArray {
                    for (item in value.value) {
                        add(toJsonElement(item))
                    }
                },
            )
        }
        is RuntimeValue.RecordVal -> buildJsonObject {
            put("type", "record")
            put(
                "value",
                buildJsonObject {
                    put("type_name", value.typeName)
                    put(
                        "fields",
                        buildJsonObject {
                            for ((fieldName, fieldVal) in value.fields) {
                                put(fieldName, toJsonElement(fieldVal))
                            }
                        },
                    )
                },
            )
        }
        is RuntimeValue.EnumVal -> buildJsonObject {
            put("type", "enum")
            put(
                "value",
                buildJsonObject {
                    put("enum_name", value.enumName)
                    put("variant", value.variant)
                    value.payload?.let { payload ->
                        put("payload", toJsonElement(payload))
                    }
                },
            )
        }
        is RuntimeValue.OptionVal -> buildJsonObject {
            put("type", "option")
            put("value", value.value?.let { toJsonElement(it) } ?: JsonNull)
        }
        is RuntimeValue.ResultVal -> buildJsonObject {
            put("type", "result")
            put(
                "value",
                buildJsonObject {
                    put("ok", value.ok)
                    put("value", toJsonElement(value.value))
                },
            )
        }
    }

    private fun fromJsonElement(element: JsonElement): RuntimeValue {
        val obj = element as? JsonObject
            ?: throw SerializationException("Expected JSON object for RuntimeValue, got: $element")
        val typePrim = requirePrimitive(obj, "type", "RuntimeValue")
        if (!typePrim.isString) {
            throw SerializationException("Expected string 'type' in RuntimeValue: $obj")
        }
        return when (val type = typePrim.content) {
            "int" -> {
                val prim = requirePrimitive(obj, "value", "int")
                if (prim.isString) {
                    throw SerializationException("Expected integer 'value' for int RuntimeValue, got string: $prim")
                }
                val v = prim.longOrNull
                    ?: throw SerializationException("Invalid integer 'value' for int RuntimeValue: $prim")
                RuntimeValue.IntVal(v)
            }
            "float" -> {
                val prim = requirePrimitive(obj, "value", "float")
                if (prim.isString) {
                    throw SerializationException("Expected numeric 'value' for float RuntimeValue, got string: $prim")
                }
                val v = prim.doubleOrNull
                    ?: throw SerializationException("Invalid float 'value' for float RuntimeValue: $prim")
                RuntimeValue.FloatVal(v)
            }
            "bool" -> {
                val prim = requirePrimitive(obj, "value", "bool")
                if (prim.isString) {
                    throw SerializationException("Expected boolean 'value' for bool RuntimeValue, got string: $prim")
                }
                val v = prim.booleanOrNull
                    ?: throw SerializationException("Invalid boolean 'value' for bool RuntimeValue: $prim")
                RuntimeValue.BoolVal(v)
            }
            "string" -> {
                val prim = requirePrimitive(obj, "value", "string")
                if (!prim.isString) {
                    throw SerializationException("Expected string 'value' for string RuntimeValue, got: $prim")
                }
                RuntimeValue.StringVal(prim.content)
            }
            "unit" -> RuntimeValue.UnitVal
            "list" -> {
                val arr = obj["value"] as? JsonArray
                    ?: throw SerializationException("Expected JSON array 'value' for list RuntimeValue: $obj")
                RuntimeValue.ListVal(arr.map { fromJsonElement(it) })
            }
            "record" -> {
                val payloadObj = obj["value"] as? JsonObject
                    ?: throw SerializationException("Expected JSON object 'value' for record RuntimeValue: $obj")
                val typeNamePrim = requirePrimitive(payloadObj, "type_name", "record")
                if (!typeNamePrim.isString) {
                    throw SerializationException("Expected string 'type_name' in record RuntimeValue: $payloadObj")
                }
                val fieldsObj = payloadObj["fields"] as? JsonObject
                    ?: throw SerializationException("Expected JSON object 'fields' in record RuntimeValue: $payloadObj")
                val fields = LinkedHashMap<String, RuntimeValue>(fieldsObj.size)
                for ((fieldName, fieldElem) in fieldsObj) {
                    fields[fieldName] = fromJsonElement(fieldElem)
                }
                RuntimeValue.RecordVal(typeName = typeNamePrim.content, fields = fields)
            }
            "enum" -> {
                val payloadObj = obj["value"] as? JsonObject
                    ?: throw SerializationException("Expected JSON object 'value' for enum RuntimeValue: $obj")
                val enumNamePrim = requirePrimitive(payloadObj, "enum_name", "enum")
                if (!enumNamePrim.isString) {
                    throw SerializationException("Expected string 'enum_name' in enum RuntimeValue: $payloadObj")
                }
                val variantPrim = requirePrimitive(payloadObj, "variant", "enum")
                if (!variantPrim.isString) {
                    throw SerializationException("Expected string 'variant' in enum RuntimeValue: $payloadObj")
                }
                val payloadElem = payloadObj["payload"]
                val payload = if (payloadElem == null || payloadElem is JsonNull) {
                    null
                } else {
                    fromJsonElement(payloadElem)
                }
                RuntimeValue.EnumVal(
                    enumName = enumNamePrim.content,
                    variant = variantPrim.content,
                    payload = payload,
                )
            }
            "option" -> {
                val innerElem = obj["value"]
                val inner = if (innerElem == null || innerElem is JsonNull) {
                    null
                } else {
                    fromJsonElement(innerElem)
                }
                RuntimeValue.OptionVal(inner)
            }
            "result" -> {
                val payloadObj = obj["value"] as? JsonObject
                    ?: throw SerializationException("Expected JSON object 'value' for result RuntimeValue: $obj")
                val okPrim = requirePrimitive(payloadObj, "ok", "result")
                if (okPrim.isString) {
                    throw SerializationException("Expected boolean 'ok' in result RuntimeValue, got string: $okPrim")
                }
                val ok = okPrim.booleanOrNull
                    ?: throw SerializationException("Invalid boolean 'ok' in result RuntimeValue: $okPrim")
                val valElem = payloadObj["value"]
                    ?: throw SerializationException("Missing 'value' in result RuntimeValue: $payloadObj")
                RuntimeValue.ResultVal(ok = ok, value = fromJsonElement(valElem))
            }
            else -> throw SerializationException("Unknown RuntimeValue type: $type")
        }
    }

    private fun requirePrimitive(obj: JsonObject, key: String, variant: String): JsonPrimitive {
        val elem = obj[key]
            ?: throw SerializationException("Missing '$key' for $variant RuntimeValue: $obj")
        if (elem is JsonNull) {
            throw SerializationException("Expected non-null '$key' for $variant RuntimeValue: $obj")
        }
        return elem as? JsonPrimitive
            ?: throw SerializationException("Expected primitive '$key' for $variant RuntimeValue: $obj")
    }
}

// MARK: - Tokens

@Serializable
enum class TokenCategory(val wireValue: String) {
    @SerialName("color")
    Color("color"),

    @SerialName("space")
    Space("space"),

    @SerialName("radius")
    Radius("radius");

    companion object {
        fun fromWire(raw: String): TokenCategory? = entries.firstOrNull { it.wireValue == raw }
    }
}

@Serializable
data class RefinelColorPair(
    val light: String,
    val dark: String,
)

@Serializable
data class ColorTokenSnapshot(
    val name: String,
    val light: String,
    val dark: String,
)

@Serializable
data class NumberTokenSnapshot(
    val name: String,
    val value: Double,
)

@Serializable
data class TokensSnapshot(
    val colors: List<ColorTokenSnapshot> = emptyList(),
    val spaces: List<NumberTokenSnapshot> = emptyList(),
    val radii: List<NumberTokenSnapshot> = emptyList(),
    @SerialName("usage_counts")
    val usageCounts: Map<String, Int> = emptyMap(),
) {
    fun color(named: String): ColorTokenSnapshot? = colors.firstOrNull { it.name == named }
    fun space(named: String): NumberTokenSnapshot? = spaces.firstOrNull { it.name == named }
    fun radius(named: String): NumberTokenSnapshot? = radii.firstOrNull { it.name == named }

    fun usageCount(tokenRef: String, category: String? = null, tokenName: String? = null): Int? {
        usageCounts[tokenRef]?.let { return it }
        if (category != null && tokenName != null) {
            usageCounts[":$category/$tokenName"]?.let { return it }
            usageCounts["$category/$tokenName"]?.let { return it }
        }
        return null
    }
}

// MARK: - Resolved Props & Provenance

@Serializable
@JsonClassDiscriminator("type")
sealed interface ResolvedPropValue {
    @Serializable
    @SerialName("string")
    data class Str(val value: String) : ResolvedPropValue

    @Serializable
    @SerialName("string_list")
    data class StringList(val values: List<String>) : ResolvedPropValue

    @Serializable
    @SerialName("number")
    data class Number(val value: Double) : ResolvedPropValue

    @Serializable
    @SerialName("percent")
    data class Percent(val value: Double) : ResolvedPropValue

    @Serializable
    @SerialName("bool")
    data class Bool(val value: Boolean) : ResolvedPropValue

    @Serializable
    @SerialName("color")
    data class Color(val light: String, val dark: String) : ResolvedPropValue

    @Serializable
    data class GradientStop(
        val light: String,
        val dark: String,
        val position: Double,
    )

    @Serializable
    @SerialName("linear_gradient")
    data class LinearGradient(
        val angle: Double,
        val stops: List<GradientStop>,
    ) : ResolvedPropValue

    @Serializable
    @SerialName("radial_gradient")
    data class RadialGradient(
        val stops: List<GradientStop>,
    ) : ResolvedPropValue

    @Serializable
    @SerialName("keyword")
    data class Keyword(val value: String) : ResolvedPropValue

    @Serializable
    data class ResolvedIconShape(
        val d: String,
        val filled: Boolean = false,
    )

    @Serializable
    @SerialName("icon")
    data class Icon(
        val name: String,
        @EncodeDefault(EncodeDefault.Mode.NEVER)
        val shapes: List<ResolvedIconShape> = emptyList(),
    ) : ResolvedPropValue

    @Serializable
    @SerialName("asset")
    data class Asset(val name: String, val path: String) : ResolvedPropValue

    @Serializable
    @SerialName("action")
    data class Action(
        val name: String,
        @EncodeDefault(EncodeDefault.Mode.NEVER)
        val args: List<RuntimeValue> = emptyList(),
    ) : ResolvedPropValue

    @Serializable
    @SerialName("state_bind")
    data class StateBind(
        @SerialName("state_name")
        val stateName: String,
        val value: String,
    ) : ResolvedPropValue
}

@Serializable
@JsonClassDiscriminator("kind")
sealed interface PropProvenance {
    @Serializable
    @SerialName("literal")
    data class Literal(val source: String) : PropProvenance

    @Serializable
    @SerialName("token")
    data class Token(
        @SerialName("token_ref")
        val tokenRef: String,
        val category: String,
        @SerialName("token_name")
        val tokenName: String,
    ) : PropProvenance

    @Serializable
    @SerialName("expression")
    data class Expression(val source: String) : PropProvenance
}

@Serializable
data class ResolvedProp(
    val name: String,
    val value: ResolvedPropValue,
    val provenance: PropProvenance,
)

// MARK: - Render Tree & Snapshots

data class FlattenedRenderNode(
    val node: RenderNode,
    val depth: Int,
)

@Serializable
data class RenderNode(
    val id: String,
    val kind: String,
    val props: List<ResolvedProp> = emptyList(),
    @SerialName("tracks_hover")
    @EncodeDefault(EncodeDefault.Mode.NEVER)
    val tracksHover: Boolean = false,
    @SerialName("tracks_press")
    @EncodeDefault(EncodeDefault.Mode.NEVER)
    val tracksPress: Boolean = false,
    @SerialName("tracks_focus")
    @EncodeDefault(EncodeDefault.Mode.NEVER)
    val tracksFocus: Boolean = false,
    @SerialName("active_branch")
    val activeBranch: Boolean? = null,
    val children: List<RenderNode> = emptyList(),
    @SerialName("source_id")
    @EncodeDefault(EncodeDefault.Mode.NEVER)
    val sourceId: String? = null,
) {
    val editableNodeId: String
        get() = sourceId ?: id

    fun prop(named: String): ResolvedProp? = props.firstOrNull { it.name == named }

    fun findNode(targetId: String): RenderNode? {
        if (id == targetId) return this
        for (child in children) {
            child.findNode(targetId)?.let { return it }
        }
        return null
    }

    fun applyingPatches(patches: Map<String, NodePatch>): RenderNode {
        val patch = patches[id]
        return copy(
            props = patch?.props ?: props,
            activeBranch = patch?.activeBranch ?: activeBranch,
            children = children.map { it.applyingPatches(patches) },
        )
    }

    fun flattenedNodes(depth: Int = 0): List<FlattenedRenderNode> {
        val out = mutableListOf(FlattenedRenderNode(this, depth))
        for (child in children) {
            out.addAll(child.flattenedNodes(depth + 1))
        }
        return out
    }
}

@Serializable
data class NodePatch(
    val id: String,
    val props: List<ResolvedProp>,
    @SerialName("active_branch")
    val activeBranch: Boolean? = null,
)

@Serializable
data class RenderDiff(
    val revision: Long,
    @SerialName("app_name")
    val appName: String? = null,
    val screen: String? = null,
    val screens: List<String>? = null,
    @SerialName("can_go_back")
    val canGoBack: Boolean? = null,
    @SerialName("replace_state")
    val replaceState: Boolean = false,
    @SerialName("state_changes")
    val stateChanges: Map<String, RuntimeValue> = emptyMap(),
    @SerialName("shared_state")
    val sharedState: Map<String, RuntimeValue>? = null,
    @SerialName("tokens_changed")
    val tokensChanged: Boolean = false,
    val tokens: TokensSnapshot? = null,
    @SerialName("node_patches")
    val nodePatches: List<NodePatch> = emptyList(),
    @SerialName("full_tree")
    val fullTree: RenderNode? = null,
    val animations: List<String> = emptyList(),
)

@Serializable
data class RuntimeSnapshot(
    @SerialName("app_name")
    val appName: String,
    val screen: String,
    val screens: List<String> = emptyList(),
    @SerialName("can_go_back")
    val canGoBack: Boolean = false,
    val tokens: TokensSnapshot,
    val capabilities: List<String> = emptyList(),
    val state: Map<String, RuntimeValue> = emptyMap(),
    @SerialName("shared_state")
    val sharedState: Map<String, RuntimeValue> = emptyMap(),
    val derived: Map<String, RuntimeValue> = emptyMap(),
    val tree: RenderNode,
    val revision: Long,
) {
    fun applyingDiff(diff: RenderDiff): RuntimeSnapshot {
        val nextScreen = diff.screen ?: screen
        val nextScreens = diff.screens ?: screens
        val nextCanGoBack = diff.canGoBack ?: canGoBack
        val nextState = if (diff.replaceState) {
            diff.stateChanges.toMap()
        } else {
            state.toMutableMap().apply { putAll(diff.stateChanges) }
        }
        val nextSharedState = diff.sharedState ?: sharedState
        val nextTokens = if (diff.tokensChanged && diff.tokens != null) diff.tokens else tokens
        val nextTree = when {
            diff.fullTree != null -> diff.fullTree
            diff.nodePatches.isNotEmpty() -> {
                val patchMap = diff.nodePatches.associateBy { it.id }
                tree.applyingPatches(patchMap)
            }
            else -> tree
        }
        return copy(
            appName = diff.appName ?: appName,
            screen = nextScreen,
            screens = nextScreens,
            canGoBack = nextCanGoBack,
            tokens = nextTokens,
            state = nextState,
            sharedState = nextSharedState,
            tree = nextTree,
            revision = diff.revision,
        )
    }
}

// MARK: - Rewrite Operations

@Serializable
@JsonClassDiscriminator("type")
sealed interface LiteralValue {
    @Serializable
    @SerialName("str")
    data class Str(val value: String) : LiteralValue

    @Serializable
    @SerialName("int")
    data class IntVal(val value: Long) : LiteralValue

    @Serializable
    @SerialName("float")
    data class FloatVal(val value: Double) : LiteralValue

    @Serializable
    @SerialName("percent")
    data class Percent(val value: Double) : LiteralValue

    @Serializable
    @SerialName("bool")
    data class BoolVal(val value: Boolean) : LiteralValue

    @Serializable
    @SerialName("keyword")
    data class Keyword(val value: String) : LiteralValue
}

@Serializable
@JsonClassDiscriminator("op")
sealed interface RewriteOp {
    @Serializable
    @SerialName("set_node_prop_literal")
    data class SetNodePropLiteral(
        @SerialName("node_id")
        val nodeId: String,
        val prop: String,
        val value: LiteralValue,
    ) : RewriteOp

    @Serializable
    @SerialName("set_node_prop_token")
    data class SetNodePropToken(
        @SerialName("node_id")
        val nodeId: String,
        val prop: String,
        @SerialName("token_ref")
        val tokenRef: String,
    ) : RewriteOp

    @Serializable
    @SerialName("set_node_prop_icon")
    data class SetNodePropIcon(
        @SerialName("node_id")
        val nodeId: String,
        val prop: String,
        @SerialName("icon_ref")
        val iconRef: String,
    ) : RewriteOp

    @Serializable
    @SerialName("remove_node_prop")
    data class RemoveNodeProp(
        @SerialName("node_id")
        val nodeId: String,
        val prop: String,
    ) : RewriteOp

    @Serializable
    @SerialName("update_color_token")
    data class UpdateColorToken(
        val name: String,
        val light: String? = null,
        val dark: String? = null,
    ) : RewriteOp

    @Serializable
    @SerialName("update_number_token")
    data class UpdateNumberToken(
        val category: TokenCategory,
        val name: String,
        val value: Double,
    ) : RewriteOp

    @Serializable
    @SerialName("toggle_stack_axis")
    data class ToggleStackAxis(
        @SerialName("node_id")
        val nodeId: String,
    ) : RewriteOp

    @Serializable
    @SerialName("move_node")
    data class MoveNode(
        @SerialName("node_id")
        val nodeId: String,
        @SerialName("target_parent_id")
        val targetParentId: String,
        val index: Int,
    ) : RewriteOp

    @Serializable
    @SerialName("replace_screen")
    data class ReplaceScreen(
        @SerialName("screen_name")
        val screenName: String? = null,
        @SerialName("new_sexpr")
        val newSexpr: String,
    ) : RewriteOp
}

// MARK: - Comparison Variants, Preview Overlay & Selection Sync

@Serializable
data class VariantSnapshot(
    val id: String,
    val title: String,
    val snapshot: RuntimeSnapshot,
    @SerialName("shared_state_keys")
    val sharedStateKeys: List<String> = emptyList(),
    @SerialName("local_state_keys")
    val localStateKeys: List<String> = emptyList(),
)

@Serializable
data class RefinelPreviewOverlay(
    @SerialName("node_overrides")
    val nodeOverrides: Map<String, Map<String, ResolvedPropValue>> = emptyMap(),
    @SerialName("color_token_overrides")
    val colorTokenOverrides: Map<String, RefinelColorPair> = emptyMap(),
    @SerialName("number_token_overrides")
    val numberTokenOverrides: Map<String, Double> = emptyMap(),
) {
    val isEmpty: Boolean
        get() = nodeOverrides.isEmpty() && colorTokenOverrides.isEmpty() && numberTokenOverrides.isEmpty()
}

@Serializable
data class RefinelSelectionState(
    @SerialName("node_id")
    val nodeId: String,
    @SerialName("node_kind")
    val nodeKind: String,
    val screen: String,
    val property: String? = null,
    @SerialName("ai_request")
    val aiRequest: String? = null,
    val props: List<ResolvedProp> = emptyList(),
)

// MARK: - WebSocket Messages (Protocol v7)

@Serializable
@JsonClassDiscriminator("type")
sealed interface ServerMessage {
    @Serializable
    @SerialName("snapshot")
    data class Snapshot(
        val snapshot: RuntimeSnapshot,
        val source: String,
        @SerialName("can_undo")
        val canUndo: Boolean = false,
        @SerialName("can_redo")
        val canRedo: Boolean = false,
    ) : ServerMessage

    @Serializable
    @SerialName("diff")
    data class Diff(
        val diff: RenderDiff,
        @SerialName("can_undo")
        val canUndo: Boolean = false,
        @SerialName("can_redo")
        val canRedo: Boolean = false,
    ) : ServerMessage

    @Serializable
    @SerialName("variants")
    data class Variants(
        val active: Boolean,
        val variants: List<VariantSnapshot> = emptyList(),
        @SerialName("can_undo")
        val canUndo: Boolean = false,
        @SerialName("can_redo")
        val canRedo: Boolean = false,
    ) : ServerMessage

    /** Wire-flattened PreviewOverlay matching Rust `#[serde(flatten)] overlay: PreviewOverlay`. */
    @Serializable
    @SerialName("preview_patch")
    data class PreviewPatch(
        @SerialName("node_overrides")
        val nodeOverrides: Map<String, Map<String, ResolvedPropValue>> = emptyMap(),
        @SerialName("color_token_overrides")
        val colorTokenOverrides: Map<String, RefinelColorPair> = emptyMap(),
        @SerialName("number_token_overrides")
        val numberTokenOverrides: Map<String, Double> = emptyMap(),
    ) : ServerMessage {
        fun toOverlay(): RefinelPreviewOverlay = RefinelPreviewOverlay(
            nodeOverrides = nodeOverrides,
            colorTokenOverrides = colorTokenOverrides,
            numberTokenOverrides = numberTokenOverrides,
        )

        companion object {
            fun fromOverlay(overlay: RefinelPreviewOverlay): PreviewPatch = PreviewPatch(
                nodeOverrides = overlay.nodeOverrides,
                colorTokenOverrides = overlay.colorTokenOverrides,
                numberTokenOverrides = overlay.numberTokenOverrides,
            )
        }
    }

    @Serializable
    @SerialName("clear_preview")
    data object ClearPreview : ServerMessage

    @Serializable
    @SerialName("selection_sync")
    data class SelectionSync(
        val selection: RefinelSelectionState? = null,
    ) : ServerMessage

    @Serializable
    @SerialName("drag_lock_state")
    data class DragLockState(
        val active: Boolean,
    ) : ServerMessage

    @Serializable
    @SerialName("capability_request")
    data class CapabilityRequest(
        @SerialName("request_id")
        val requestId: String,
        val capability: String,
        val args: List<RuntimeValue> = emptyList(),
    ) : ServerMessage

    @Serializable
    @SerialName("edit_ack")
    data class EditAck(
        val ok: Boolean,
        val revision: Long,
        val error: String? = null,
    ) : ServerMessage

    @Serializable
    @SerialName("error")
    data class Error(
        val message: String,
    ) : ServerMessage
}

@Serializable
@JsonClassDiscriminator("type")
sealed interface ClientMessage {
    @Serializable
    @SerialName("invoke_action")
    data class InvokeAction(
        val action: String,
        val args: List<RuntimeValue> = emptyList(),
    ) : ClientMessage

    @Serializable
    @SerialName("invoke_event")
    data class InvokeEvent(
        val event: String,
        @SerialName("source_id")
        val sourceId: String,
    ) : ClientMessage

    @Serializable
    @SerialName("set_state")
    data class SetState(
        val name: String,
        val value: RuntimeValue,
    ) : ClientMessage

    @Serializable
    @SerialName("set_viewport")
    data class SetViewport(
        val width: Double,
        val height: Double,
    ) : ClientMessage

    @Serializable
    @SerialName("set_interaction_state")
    data class SetInteractionState(
        val hovered: List<String> = emptyList(),
        val pressed: List<String> = emptyList(),
        val focused: String? = null,
    ) : ClientMessage

    @Serializable
    @SerialName("select_node")
    data class SelectNode(
        @SerialName("node_id")
        val nodeId: String? = null,
        val property: String? = null,
        @SerialName("ai_request")
        val aiRequest: String? = null,
    ) : ClientMessage

    @Serializable
    @SerialName("commit_edit")
    data class CommitEdit(
        val ops: List<RewriteOp>,
    ) : ClientMessage

    /** Wire-flattened PreviewOverlay matching Rust `#[serde(flatten)] overlay: PreviewOverlay`. */
    @Serializable
    @SerialName("preview_patch")
    data class PreviewPatch(
        @SerialName("node_overrides")
        val nodeOverrides: Map<String, Map<String, ResolvedPropValue>> = emptyMap(),
        @SerialName("color_token_overrides")
        val colorTokenOverrides: Map<String, RefinelColorPair> = emptyMap(),
        @SerialName("number_token_overrides")
        val numberTokenOverrides: Map<String, Double> = emptyMap(),
    ) : ClientMessage {
        fun toOverlay(): RefinelPreviewOverlay = RefinelPreviewOverlay(
            nodeOverrides = nodeOverrides,
            colorTokenOverrides = colorTokenOverrides,
            numberTokenOverrides = numberTokenOverrides,
        )

        companion object {
            fun fromOverlay(overlay: RefinelPreviewOverlay): PreviewPatch = PreviewPatch(
                nodeOverrides = overlay.nodeOverrides,
                colorTokenOverrides = overlay.colorTokenOverrides,
                numberTokenOverrides = overlay.numberTokenOverrides,
            )
        }
    }

    @Serializable
    @SerialName("clear_preview")
    data object ClearPreview : ClientMessage

    @Serializable
    @SerialName("set_drag_lock")
    data class SetDragLock(
        val active: Boolean,
    ) : ClientMessage

    @Serializable
    @SerialName("undo")
    data object Undo : ClientMessage

    @Serializable
    @SerialName("redo")
    data object Redo : ClientMessage

    @Serializable
    @SerialName("invoke_variant_action")
    data class InvokeVariantAction(
        @SerialName("variant_id")
        val variantId: String,
        val action: String,
        val args: List<RuntimeValue> = emptyList(),
    ) : ClientMessage

    @Serializable
    @SerialName("set_variant_state")
    data class SetVariantState(
        @SerialName("variant_id")
        val variantId: String,
        val name: String,
        val value: RuntimeValue,
    ) : ClientMessage

    @Serializable
    @SerialName("adopt_variant")
    data class AdoptVariant(
        @SerialName("variant_id")
        val variantId: String,
    ) : ClientMessage

    @Serializable
    @SerialName("dismiss_variants")
    data object DismissVariants : ClientMessage

    @Serializable
    @SerialName("capability_result")
    data class CapabilityResult(
        @SerialName("request_id")
        val requestId: String,
        val ok: Boolean,
        val value: RuntimeValue? = null,
        val error: String? = null,
    ) : ClientMessage

    @Serializable
    @SerialName("set_mock_mode")
    data class SetMockMode(
        val enabled: Boolean,
    ) : ClientMessage
}

// MARK: - Hex Color Utilities (Pure Kotlin, JVM-testable)

data class RefinelRgba(
    val red: Float,
    val green: Float,
    val blue: Float,
    val alpha: Float = 1f,
) {
    fun toHexString(): String {
        val r = (red.coerceIn(0f, 1f) * 255f).roundToInt()
        val g = (green.coerceIn(0f, 1f) * 255f).roundToInt()
        val b = (blue.coerceIn(0f, 1f) * 255f).roundToInt()
        val a = (alpha.coerceIn(0f, 1f) * 255f).roundToInt()
        return if (a < 255) {
            String.format(Locale.US, "#%02X%02X%02X%02X", r, g, b, a)
        } else {
            String.format(Locale.US, "#%02X%02X%02X", r, g, b)
        }
    }

    fun toHsv(): FloatArray {
        val maxC = maxOf(red, green, blue)
        val minC = minOf(red, green, blue)
        val delta = maxC - minC
        val hue = when {
            delta == 0f -> 0f
            maxC == red -> 60f * (((green - blue) / delta) % 6f)
            maxC == green -> 60f * (((blue - red) / delta) + 2f)
            else -> 60f * (((red - green) / delta) + 4f)
        }.let { if (it < 0f) it + 360f else it }
        val sat = if (maxC == 0f) 0f else delta / maxC
        return floatArrayOf(hue, sat, maxC)
    }

    companion object {
        fun parseHex(hex: String): RefinelRgba? {
            val cleaned = hex.trim().removePrefix("#")
            if (cleaned.length != 6 && cleaned.length != 8) return null
            val parsed = cleaned.toULongOrNull(16) ?: return null
            return if (cleaned.length == 6) {
                val r = ((parsed shr 16) and 0xFFu).toInt() / 255f
                val g = ((parsed shr 8) and 0xFFu).toInt() / 255f
                val b = (parsed and 0xFFu).toInt() / 255f
                RefinelRgba(r, g, b, 1f)
            } else {
                val r = ((parsed shr 24) and 0xFFu).toInt() / 255f
                val g = ((parsed shr 16) and 0xFFu).toInt() / 255f
                val b = ((parsed shr 8) and 0xFFu).toInt() / 255f
                val a = (parsed and 0xFFu).toInt() / 255f
                RefinelRgba(r, g, b, a)
            }
        }

        fun fromHsv(hue: Float, saturation: Float, value: Float, alpha: Float = 1f): RefinelRgba {
            val h = ((hue % 360f) + 360f) % 360f
            val s = saturation.coerceIn(0f, 1f)
            val v = value.coerceIn(0f, 1f)
            val c = v * s
            val x = c * (1f - kotlin.math.abs((h / 60f) % 2f - 1f))
            val m = v - c
            val (r1, g1, b1) = when {
                h < 60f -> Triple(c, x, 0f)
                h < 120f -> Triple(x, c, 0f)
                h < 180f -> Triple(0f, c, x)
                h < 240f -> Triple(0f, x, c)
                h < 300f -> Triple(x, 0f, c)
                else -> Triple(c, 0f, x)
            }
            return RefinelRgba(
                red = (r1 + m).coerceIn(0f, 1f),
                green = (g1 + m).coerceIn(0f, 1f),
                blue = (b1 + m).coerceIn(0f, 1f),
                alpha = alpha.coerceIn(0f, 1f),
            )
        }
    }
}
