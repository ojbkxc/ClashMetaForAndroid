package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.*
import kotlinx.serialization.json.*
import java.net.IDN
import java.util.Locale
import java.util.UUID
import java.util.concurrent.TimeUnit

/**
 * Explicit read of the pinned meow-rs 5ace539 /connections response, not the
 * ranking projection. No raw object is returned to IPC/UI or retained.
 * See meow-tunnel/statistics.rs ConnectionInfo, tcp.rs connection_chain
 * and meow-api/routes.rs ConnectionsResponse. The chain is the complete
 * *recorded* policy chain in leaf-first order, not proof of a successful
 * connection or the physical egress. TCP is registered before dialing,
 * and group selection can race another dial.
 */
internal object RustConnectionDetailsParser {
    const val MAX_BODY_BYTES = 8 * 1024 * 1024
    private const val MAX_CHAIN = 8
    private const val MAX_NAME = 128
    private val UUID_SHAPE = Regex("[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
    private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)*")
    private val RULE = Regex("[A-Za-z][A-Za-z0-9_-]{0,31}")
    private val DOMAIN_LABEL = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")

    /** Source trust is established by the owner/reader, never by JSON fields.
     * No per-row state is guessed when a producer field is missing. */
    class Parsed internal constructor(val entries: List<ConnectionObservation>, val complete: Boolean) {
        override fun toString() = "RustConnectionDetailsParser.Parsed(<redacted>)"
    }

    // The pinned controller serializes all fields, but field values can be
    // absent/unknown (e.g. no Android owner, or no recorded rule/chain).
    val capabilities = ConnectionDetailCapabilities(
        stableIds = true, application = true, destination = true, matchedRule = true,
        actualChain = true, counters = true,
    )

    fun parse(snapshot: JsonObject, checkpoint: () -> Unit = {}): Parsed {
        checkpoint()
        val connections = snapshot["connections"] as? JsonArray ?: controlError("invalid_connections")
        if (connections.size > ActiveConnectionSnapshot.MAX_OBSERVATIONS) controlError("too_many_connections")
        // Require the actual response envelope, not a generic object which
        // happens to contain a list. Aggregate totals are NOT per-row counters.
        if (snapshot.counter("uploadTotal") == null || snapshot.counter("downloadTotal") == null ||
            snapshot.counter("memory") == null) controlError("invalid_connections")
        val ids = HashSet<UUID>(connections.size)
        val entries = ArrayList<ConnectionObservation>(connections.size)
        for (element in connections) {
            checkpoint()
            val row = element as? JsonObject ?: controlError("invalid_connections")
            val rawId = row.string("id")
            if (rawId == null || !UUID_SHAPE.matches(rawId)) controlError("invalid_connection_id")
            val id = try { UUID.fromString(rawId) } catch (_: IllegalArgumentException) {
                controlError("invalid_connection_id")
            }
            if (id == UUID(0, 0) || !ids.add(id)) controlError("invalid_connection_id")
            val metadata = when (val item = row["metadata"]) {
                null, JsonNull -> null
                is JsonObject -> item
                else -> controlError("invalid_connections")
            }
            // Android FFI currently tags TUN capture as ConnType::Inner,
            // applying OS connection-owner UID/package lookup; some TUN
            // implementations can tag Tun. Never infer from processPath,
            // inbound user, hostname or arbitrary process name alone.
            val uid = metadata?.integer("uid")?.takeIf { it in 1..Int.MAX_VALUE.toLong() }?.toInt()
            val candidate = metadata?.string("process")?.takeIf {
                metadata.string("type") in setOf("Inner", "Tun") && uid != null &&
                    it.length <= MAX_NAME && PACKAGE.matches(it)
            }
            val upload = row.counter("upload")
            val download = row.counter("download")
            val counters = if (upload != null && download != null) ConnectionCounters(upload, download) else null
            val type = row.string("rule")?.takeIf(RULE::matches)
            // No reconstruction of a rule from mode, host, groups or a static config.
            // Non-domain payloads (regex/process path/provider text etc.) intentionally
            // omitted at present; the common model validates the sanitized domain.
            val rule = type?.let {
                val canonical = it.replace("-", "").replace("_", "").uppercase(Locale.ROOT)
                val payload = if (canonical in setOf("DOMAIN", "DOMAINSUFFIX"))
                    row.string("rulePayload")?.let(::safeDomain) else null
                ConnectionRuleHit(it, payload)
            }
            val chain = parseChain(row["chains"])
            entries.add(ConnectionObservation(
                id, candidate, uid.takeIf { candidate != null }, metadata?.let(::destination),
                rule, chain, counters,
            ))
        }
        checkpoint()
        // Upstream returns an empty zero envelope on a serialization failure,
        // indistinguishable from an idle sample. Even with tracking enabled,
        // an empty observation cannot prove no active flows. Also, live table
        // iteration is not a simultaneous or historical flow census.
        return Parsed(entries, entries.isNotEmpty())
    }

    private fun JsonObject.string(key: String): String? =
        (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun JsonObject.integer(key: String): Long? =
        (get(key) as? JsonPrimitive)?.takeUnless { it.isString }?.longOrNull

    private fun JsonObject.counter(key: String): Long? {
        val field = get(key)
        if (field == null || field == JsonNull) return null
        return integer(key)?.takeIf { it >= 0L } ?: controlError("invalid_connection_counter")
    }

    private fun parseChain(field: JsonElement?): ConnectionActualChain? {
        val chain = field as? JsonArray ?: return null
        // No prefix truncation: return the complete recorded list or unknown.
        if (chain.size !in 1..MAX_CHAIN) return null
        val names = ArrayList<String>(chain.size)
        for (element in chain) {
            val name = (element as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return null
            if (name.length !in 1..MAX_NAME || name.isBlank() || name.any {
                    Character.isISOControl(it) || Character.getType(it) == Character.FORMAT.toInt() ||
                        it in "/\\@?=#"
                } || name.contains("://")) return null
            names.add(name)
        }
        return ConnectionActualChain(names, ConnectionChainOrder.LEAF_FIRST)
    }

    private fun destination(metadata: JsonObject): ConnectionDestination? {
        val dnsMode = metadata.string("dnsMode")
        // Unknown DNS mode cannot prove a literal is not synthetic. Recorded
        // valid host labels still can be shown. Never look up/reverse-resolve.
        val allowAddress = dnsMode in setOf("normal", "mapping")
        fun host(raw: String?): ConnectionDestination? {
            if (raw == null || raw.length !in 1..253) return null
            if (':' in raw || raw.all { it in "0123456789." }) {
                return if (allowAddress) address(raw) else null
            }
            return safeDomain(raw)?.let { ConnectionDestination(ConnectionDestinationKind.DOMAIN, it) }
        }
        return host(metadata.string("host")) ?: host(metadata.string("sniffHost")) ?:
            if (allowAddress) metadata.string("destinationIP")?.let(::address) else null
    }

    private fun safeDomain(value: String): String? {
        if (value.length !in 1..253 || value.any {
                it.isWhitespace() || it in "/\\@:#?%[]=" || Character.isISOControl(it) ||
                    Character.getType(it) == Character.FORMAT.toInt()
            }) return null
        return try {
            IDN.toASCII(value.removeSuffix("."), IDN.USE_STD3_ASCII_RULES).lowercase(Locale.ROOT)
                .takeIf { it.length in 1..253 && it.split('.').all(DOMAIN_LABEL::matches) }
        } catch (_: IllegalArgumentException) { null }
    }

    /** Classify only plausible literals. Shared model validates format again.
     * No DNS, socket lookup, URL parsing or fake-IP substitution. */
    private fun address(value: String): ConnectionDestination? = when {
        value.length in 7..15 && value.all { it in "0123456789." } ->
            ConnectionDestination(ConnectionDestinationKind.IPV4, value)
        value.length in 2..45 && ':' in value && value.all { it in "0123456789abcdefABCDEF:." } ->
            ConnectionDestination(ConnectionDestinationKind.IPV6, value)
        else -> null
    }
}

/**
 * Narrow blocking adapter for one authorized local screen read. The caller
 * supplies a verified service owner/profile/ready generation and the actual
 * known tracker capability; headless/no-API mode must never be declared supported.
 * Keeps no connection history or samples. Existing RustControlHttp restricts
 * transport to authenticated numeric loopback with bounded HTTP/JSON parsing.
 */
internal class RustConnectionDetailsReader(
    private val active: () -> RustControllerEndpoint?,
    /** Monotonic Rust controller invalidation generation from the owning runtime. */
    private val runtimeEpoch: () -> Long,
    /** Android caller supplies SystemClock.elapsedRealtimeNanos (same clock for both samples). */
    private val elapsedNanos: () -> Long,
) {
    private val http = RustControlHttp(active)

    /**
     * Call off-main-thread, inside service single-flight. [currentScope] must
     * independently check ready owner/profile/load generation, not echo expected.
     * The caller checks the same scope again before publishing/reading pages,
     * and releases samples on page exit, profile change or disconnect.
     * [trackingAvailable] is the verified producer capability, not a UI default.
     * Transport/auth/cancellation exceptions remain errors, not an empty success.
     */
    fun read(
        expected: ConnectionScope,
        trackingAvailable: Boolean,
        currentScope: () -> ConnectionScope?,
        previous: ActiveConnectionSnapshot?,
        verifyApplication: (String, Int?) -> Boolean,
        ensureActive: () -> Unit = {},
    ): ConnectionSnapshotResult {
        ensureActive()
        if (expected.engine != ConnectionEngine.RUST || currentScope() != expected) {
            return ConnectionSnapshotResult.Stale
        }
        if (!trackingAvailable) return ConnectionSnapshotResult.Unsupported
        val ep = active() ?: return ConnectionSnapshotResult.Stale
        val epoch = runtimeEpoch()
        val started = System.nanoTime()
        fun checkpoint() {
            ensureActive()
            if (Thread.currentThread().isInterrupted) controlError("interrupted")
            if (active() !== ep || runtimeEpoch() != epoch) controlError("engine_changed")
            if (System.nanoTime() - started >= TimeUnit.MILLISECONDS.toNanos(1_900)) controlError("timeout")
        }
        return try {
            checkpoint()
            val document = http.request(ep, "GET", "/connections",
                maxBodyBytes = RustConnectionDetailsParser.MAX_BODY_BYTES,
                timeoutMillis = 1_900, checkpoint = ::checkpoint)
            // Sample time taken from real elapsed clock at observation receipt,
            // not at an arbitrary fixed poll interval or from tracker.start.
            val sampledAt = elapsedNanos().takeIf { it >= 0L } ?: controlError("invalid_sample_time")
            checkpoint()
            if (currentScope() != expected) return ConnectionSnapshotResult.Stale
            val parsed = RustConnectionDetailsParser.parse(document, ::checkpoint)
            val token = ConnectionSampleToken(expected, UUID.randomUUID(), sampledAt)
            val current = currentScope()
            checkpoint()
            val result = ActiveConnectionSnapshot.create(
                token, current, RustConnectionDetailsParser.capabilities, parsed.complete,
                parsed.entries, previous,
            ) { packageName, uid ->
                checkpoint()
                verifyApplication(packageName, uid)
            }
            checkpoint()
            if (currentScope() != expected) ConnectionSnapshotResult.Stale else {
                checkpoint()
                result
            }
        } catch (failure: RustControlException) {
            // An invalidated endpoint/profile cannot report success or an error from its predecessor.
            ensureActive()
            if (active() !== ep || runtimeEpoch() != epoch || currentScope() != expected ||
                failure.code == "engine_changed") ConnectionSnapshotResult.Stale
            else when (failure.code) {
                "too_many_connections" -> ConnectionSnapshotResult.LimitExceeded
                "invalid_connections", "invalid_connection_id", "invalid_connection_counter" ->
                    ConnectionSnapshotResult.InvalidObservation
                // Unsupported endpoint only on an authenticated controller with same owner.
                "http_404", "http_405", "http_501" -> ConnectionSnapshotResult.Unsupported
                else -> throw failure
            }
        }
    }
}
