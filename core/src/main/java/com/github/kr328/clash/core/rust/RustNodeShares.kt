package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.bridge.Bridge
import kotlinx.serialization.json.*
import java.io.File
import java.net.URI
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.TimeUnit

/** Produced by the authenticated native startup after reading back the exact
 * staged bytes. The private staging file is deliberately deleted at return. */
internal data class RustStartedConfigReceipt(val endpoint: RustControllerEndpoint, val digest: String)

/** Registry binds a user-owned static File profile to the actual successful
 * Rust start. Never retain a credential, URI or raw configuration row. */
internal class RustNodeShares(
    private val active: () -> RustControllerEndpoint?,
    private val readRoutes: (RustControllerEndpoint, Long) -> JsonObject,
    private val queryStatic: (File, String, String, String) -> String,
    private val exportStatic: (File, String, String, String, String) -> String,
    private val clock: () -> Long = System::nanoTime,
) {
    private data class Binding(val ep: RustControllerEndpoint, val path: File,
        val sourceDigest: String, val verifiedRuntimeDigest: String)
    private data class Member(val group: String, val name: String, val type: String)
    private data class Request(val binding: Binding, val epoch: Long, val operation: Long, val member: Member)
    private data class Ticket(val request: Request, val id: String, val nonce: String,
        val liveDigest: String, val rowDigest: String, val expires: Long)

    private var binding: Binding? = null
    private var epoch = 0L
    private var operation = 0L
    private val byMember = HashMap<Member, String>()
    private val members = HashMap<String, Member>()
    private var ticket: Ticket? = null

    /** Only the caller owning a verified File-profile start invokes this. */
    fun bind(receipt: RustStartedConfigReceipt, path: File, sourceDigest: String, expectedPreparedDigest: String) {
        val checked = runCatching {
            if (!digestPattern.matches(receipt.digest) || receipt.digest != expectedPreparedDigest ||
                !digestPattern.matches(sourceDigest)) null
            else Binding(receipt.endpoint, path.canonicalFile, sourceDigest, receipt.digest)
                .takeIf { sourceCurrent(it) }
        }.getOrNull()
        synchronized(this) {
            clearLocked()
            binding = checked?.takeIf { active() === receipt.endpoint }
        }
    }

    /** Network invalidation, mode/selection change, stop or reset retires
     * visible IDs and all pending confirmations. A live immutable source can
     * be reused on a subsequent list snapshot, but a stopped one cannot. */
    @Synchronized fun invalidate() {
        clearLocked()
        if (binding?.ep !== active()) binding = null
    }

    @Synchronized fun clear() {
        clearLocked()
        binding = null
    }

    private fun clearLocked() {
        epoch++
        operation++
        byMember.clear()
        members.clear()
        ticket = null
    }

    /** An ID is provisional: it isn't a credential or permission to export.
     * Static lossless encoding and live membership are checked on long-press. */
    @Synchronized fun idFor(ep: RustControllerEndpoint, group: String, name: String, type: String): String {
        if (binding?.ep !== ep || active() !== ep || group == "GLOBAL" ||
            !safeName(group) || !safeName(name) || group == name || type !in shareTypes) return ""
        val member = Member(group, name, type)
        byMember[member]?.let { return it }
        if (members.size >= MAX_MEMBERS) return ""
        return UUID.randomUUID().toString().also {
            byMember[member] = it
            members[it] = member
        }
    }

    private fun current(request: Request): Boolean = synchronized(this) {
        binding === request.binding && epoch == request.epoch && operation == request.operation &&
            active() === request.binding.ep && !Thread.currentThread().isInterrupted
    }

    @Synchronized private fun request(path: File, group: String, id: String): Request? {
        val loaded = binding ?: return null
        if (active() !== loaded.ep || path != loaded.path) return null
        val member = members[id]?.takeIf { it.group == group } ?: return null
        return Request(loaded, epoch, operation, member)
    }

    private fun remainingMillis(start: Long): Long =
        TimeUnit.NANOSECONDS.toMillis(TimeUnit.MILLISECONDS.toNanos(BUDGET_MS) - (clock() - start))

    private fun sourceCurrent(binding: Binding): Boolean =
        digestFile(binding.path.resolve("config.yaml")) == binding.sourceDigest

    private fun live(request: Request, start: Long): String? {
        if (!current(request)) return null
        val remaining = remainingMillis(start)
        if (remaining <= 0) return null
        val proxies = readRoutes(request.binding.ep, remaining)
        if (!current(request) || remainingMillis(start) <= 0) return null
        val member = request.member
        val leaf = proxies[member.name] as? JsonObject ?: return null
        val group = proxies[member.group] as? JsonObject ?: return null
        // Pinned Meow uses provider-name="" for inline declarations. Missing
        // evidence, groups, provider entries and changed types are unavailable.
        if (leaf.str("name") != member.name || leaf.str("type") != member.type ||
            leaf.str("provider-name") != "" || "all" in leaf ||
            group.str("name") != member.group || group.str("type") !in groupTypes ||
            group["hidden"] == JsonPrimitive(true)) return null
        val all = group["all"] as? JsonArray ?: return null
        if (all.size !in 1..MAX_MEMBERS) return null
        val names = all.map {
            (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content?.takeIf(::safeName) ?: return null
        }
        if (names.toSet().size != names.size || names.count { it == member.name } != 1) return null
        // Retire a pending confirmation on group membership, selection or pin
        // changes instead of binding a same-name row to a later observation.
        return digestBytes(buildJsonObject {
            put("group", member.group)
            put("name", member.name)
            put("type", member.type)
            put("groupType", group.str("type").orEmpty())
            put("now", group.str("now").orEmpty())
            put("fixed", group.str("fixed").orEmpty())
            put("all", all)
        }.toString().toByteArray(Charsets.UTF_8))
    }

    /** Capability query returns only a one-time opaque nonce. The static
     * helper returns a row digest, never the URI before user confirmation. */
    fun query(path: File, group: String, id: String): String = runCatching {
        val start = clock()
        val requested = synchronized(this) {
            operation++
            ticket = null
            request(path.canonicalFile, group, id)
        } ?: return ""
        if (!sourceCurrent(requested.binding)) return ""
        val observed = live(requested, start) ?: return ""
        val rowDigest = queryStatic(requested.binding.path, group, requested.member.name,
            requested.binding.sourceDigest).takeIf(digestPattern::matches) ?: return ""
        if (!sourceCurrent(requested.binding) || live(requested, start) != observed ||
            remainingMillis(start) <= 0) return ""
        synchronized(this) {
            if (!current(requested) || members[id] != requested.member) return ""
            UUID.randomUUID().toString().also { nonce ->
                ticket = Ticket(requested, id, nonce, observed, rowDigest,
                    clock() + TimeUnit.SECONDS.toNanos(60))
            }
        }
    }.getOrDefault("")

    /** Consume before validation. Every failed export requires new confirmation. */
    fun export(path: File, group: String, id: String, nonce: String): String = runCatching {
        val start = clock()
        val chosen = synchronized(this) {
            val saved = ticket
            ticket = null
            saved
        }?.takeIf {
            it.nonce == nonce && it.id == id && it.request.member.group == group &&
                path.canonicalFile == it.request.binding.path && clock() - it.expires <= 0 &&
                current(it.request)
        } ?: return ""
        val request = chosen.request
        if (!sourceCurrent(request.binding) || live(request, start) != chosen.liveDigest ||
            !current(request) || clock() - chosen.expires > 0 || remainingMillis(start) <= 0) return ""
        val uri = exportStatic(request.binding.path, group, request.member.name,
            request.binding.sourceDigest, chosen.rowDigest)
        if (!validUri(uri, request.member.type) || !sourceCurrent(request.binding) ||
            live(request, start) != chosen.liveDigest || !current(request) ||
            clock() - chosen.expires > 0 || remainingMillis(start) <= 0) return ""
        uri
    }.getOrDefault("")

    companion object {
        private const val MAX_CONFIG = 8 * 1024 * 1024
        private const val MAX_MEMBERS = 4096
        private const val BUDGET_MS = 2_500L
        private val digestPattern = Regex("[0-9a-f]{64}")
        // The static Rust preview does not preserve the explicit VLESS
        // xudp semantics required by the lossless encoder. Do not advertise it.
        private val shareTypes = setOf("Hysteria2", "AnyTLS")
        private val groupTypes = setOf("Selector", "URLTest", "Fallback")
        private fun JsonObject.str(key: String): String? =
            (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content
        private fun safeName(value: String) = value.isNotBlank() && value.length <= 256 &&
            value.toByteArray(Charsets.UTF_8).size <= 512 && value.none { it.isISOControl() || it == ',' }
        fun digestBytes(bytes: ByteArray): String =
            MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it.toInt() and 255) }

        fun digestFile(file: File): String? = runCatching {
            if (!file.isFile || file.length() !in 1..MAX_CONFIG.toLong()) return null
            val digest = MessageDigest.getInstance("SHA-256")
            val buffer = ByteArray(64 * 1024)
            var count = 0L
            file.inputStream().use { stream ->
                while (true) {
                    val n = stream.read(buffer)
                    if (n < 0) break
                    count += n
                    if (count > MAX_CONFIG || Thread.currentThread().isInterrupted) return null
                    digest.update(buffer, 0, n)
                }
            }
            digest.digest().joinToString("") { "%02x".format(it.toInt() and 255) }
        }.getOrNull()

        private fun validUri(value: String, type: String): Boolean {
            if (value.length !in 1..1800 || value.any(Char::isISOControl)) return false
            return runCatching {
                val uri = URI(value)
                val scheme = when (type) {
                    "Hysteria2" -> "hysteria2"
                    "AnyTLS" -> "anytls"
                    else -> return false
                }
                uri.scheme == scheme && !uri.host.isNullOrBlank() && uri.port in 1..65535 &&
                    !uri.rawUserInfo.isNullOrBlank()
            }.getOrDefault(false)
        }
    }
}

internal object RustNodeShareRuntime {
    private val http = RustControlHttp(RustEngineRuntime::controller)
    val shares = RustNodeShares(
        RustEngineRuntime::controller,
        { ep, budget ->
            http.request(ep, "GET", "/proxies", maxBodyBytes = 8 * 1024 * 1024,
                timeoutMillis = budget.coerceIn(1L, 2_500L))["proxies"] as? JsonObject ?: controlError("invalid_snapshot")
        },
        { path, group, name, digest -> Bridge.nativeQueryRustNodeShare(path.absolutePath, group, name, digest) },
        { path, group, name, digest, row -> Bridge.nativeExportRustNodeShare(path.absolutePath, group, name, digest, row) },
    )
}
