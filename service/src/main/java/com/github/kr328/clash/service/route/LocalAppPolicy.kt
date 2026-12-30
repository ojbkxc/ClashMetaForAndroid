package com.github.kr328.clash.service.route

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.UUID

/** Separate from the v1 website file: old releases and the Rust preview must
 * not accidentally consume or overwrite another engine policy. UID is never persisted. */
@Serializable
internal data class LocalAppBinding(
    val packageName: String,
    val signingSha256: String,
    val group: String,
    val source: String,
    val fingerprint: String,
)

@Serializable
internal data class LocalAppPolicy(
    val version: Int,
    val engine: String,
    val profileId: String,
    val revision: String,
    val routes: List<LocalAppBinding>,
) {
    fun validate(id: UUID, expectedEngine: String = "go"): LocalAppPolicy {
        require(version == 1 && expectedEngine in setOf("go", "rust") && engine == expectedEngine && profileId == id.toString())
        require(revision == "0" || runCatching { UUID.fromString(revision).toString() == revision }.getOrDefault(false))
        require(revision != "0" || routes.isEmpty())
        require(routes.size <= MAX_ROUTES && routes.map { it.packageName }.distinct().size == routes.size)
        require(routes.all {
            validPackage(it.packageName) && validGroup(it.group) && isDigest(it.signingSha256) &&
                isDigest(it.source) && isDigest(it.fingerprint)
        })
        return this
    }

    fun edit(packageName: String, binding: LocalAppBinding?, reconfirm: Boolean = false): LocalAppPolicy {
        require(validPackage(packageName) && (binding == null || binding.packageName == packageName))
        val next = routes.filterNot { it.packageName == packageName } + listOfNotNull(binding)
        if (next.toSet() == routes.toSet() && !reconfirm) return this
        return copy(revision = UUID.randomUUID().toString(), routes = next).validate(UUID.fromString(profileId), engine)
    }

    /** Disabled Rust routing cannot silently omit a saved same-source app
     * rule, including a legacy Go binding projected as needing re-selection.
     * Explicit empty Rust policy or rules for a different source are not claims
     * about the current profile. No UID lookup or policy write is performed.
     */
    fun requireUnwiredRustCompatible(source: String) {
        require(engine == "rust" && isDigest(source))
        check(routes.none { it.source == source }) { "subscription:rust:app-routes" }
    }

    fun reset(): LocalAppPolicy = if (routes.isEmpty()) this else
        copy(revision = UUID.randomUUID().toString(), routes = emptyList())

    companion object {
        const val MAX_ROUTES = 128
        const val MAX_BYTES = 192 * 1024
        private val digest = Regex("[0-9a-f]{64}")
        private val packagePattern = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)*")
        fun empty(id: UUID, engine: String = "go") = LocalAppPolicy(1, engine, id.toString(), "0", emptyList())
        fun isDigest(value: String): Boolean = digest.matches(value)
        fun validPackage(value: String): Boolean = value.length in 1..255 && packagePattern.matches(value)
        fun validGroup(value: String): Boolean = value.isNotBlank() && value != "GLOBAL" && value.length <= 256 &&
            value.toByteArray(Charsets.UTF_8).size <= 512 && value.none { it.isISOControl() || it == ',' }
    }
}

internal object LocalAppPolicyCodec {
    private val json = Json { encodeDefaults = true; ignoreUnknownKeys = false }
    fun encode(id: UUID, policy: LocalAppPolicy, engine: String = "go"): ByteArray =
        json.encodeToString(LocalAppPolicy.serializer(), policy.validate(id, engine))
            .toByteArray(Charsets.UTF_8).also { require(it.size <= LocalAppPolicy.MAX_BYTES) }
    fun decode(id: UUID, data: ByteArray, engine: String = "go"): LocalAppPolicy {
        require(data.size <= LocalAppPolicy.MAX_BYTES)
        val text = Charsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(data)).toString()
        LocalPolicyJsonKeys.requireUnique(text)
        return json.decodeFromString(LocalAppPolicy.serializer(), text).validate(id, engine)
    }
}
