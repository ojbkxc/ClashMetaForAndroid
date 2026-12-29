package com.github.kr328.clash.core.go

import com.github.kr328.clash.core.model.*
import kotlinx.serialization.json.*
import java.util.Locale
import java.util.UUID
import java.util.concurrent.CancellationException
import java.util.concurrent.TimeUnit

/** Error codes only; never include an engine receipt, destination, app or rule payload. */
internal class GoConnectionDetailsException(val code: String) : IllegalStateException("connection_details:$code")

/** Decode the bounded local Go tracker projection, not the traffic ranking.
 * Neither the JSON scope nor the informational wall clock establishes owner,
 * profile, generation or sample time; the reader must independently establish them.
 */
internal object GoConnectionDetailsParser {
    const val MAX_BODY_BYTES = 8 * 1024 * 1024
    private const val MAX_DEPTH = 8
    private const val MAX_STRUCTURAL = 4096 * 96 + 128
    private const val MAX_CHAIN = 8
    private const val MAX_NAME = 128
    private val UUID_SHAPE = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
    private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)*")
    private val DOMAIN_LABEL = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
    private val RULES = setOf(
        "Domain", "DomainSuffix", "DomainKeyword", "DomainRegex", "DomainWildcard",
        "GeoSite", "GeoIP", "SrcGeoIP", "IPASN", "SrcIPASN", "IPCIDR", "SrcIPCIDR",
        "IPSuffix", "SrcIPSuffix", "SrcPort", "DstPort", "InPort", "InUser", "InName",
        "InType", "ProcessName", "ProcessPath", "ProcessNameRegex", "ProcessPathRegex",
        "ProcessNameWildcard", "ProcessPathWildcard", "RematchName", "Match", "RuleSet",
        "Network", "DSCP", "Uid", "SubRules", "AND", "OR", "NOT",
    )

    val capabilities = ConnectionDetailCapabilities(
        stableIds = true, application = true, destination = true, matchedRule = true,
        actualChain = true, counters = true,
    )

    class Parsed internal constructor(val entries: List<ConnectionObservation>, val complete: Boolean) {
        override fun toString() = "GoConnectionDetailsParser.Parsed(<redacted>)"
    }

    fun parse(raw: String, checkpoint: () -> Unit = {}): Parsed {
        checkpoint()
        preflight(raw, checkpoint)
        // The producer is internal/native, but fail closed on a corrupt
        // receipt. JSON exceptions can contain sensitive input, so discard
        // the original exception/message instead of passing it to callers.
        val snapshot = try { Json.parseToJsonElement(raw) as? JsonObject }
            catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { null } ?: fail("invalid_connections")
        checkpoint()
        if (snapshot.string("scope") != "active" || snapshot.integer("sampledAtEpochMs") == null)
            fail("invalid_connections")
        val complete = when ((snapshot["complete"] as? JsonPrimitive)?.takeUnless { it.isString }?.content) {
            "true" -> true
            "false" -> false
            else -> fail("invalid_connections")
        }
        val rows = snapshot["entries"] as? JsonArray ?: fail("invalid_connections")
        if (rows.size > ActiveConnectionSnapshot.MAX_OBSERVATIONS) fail("too_many_connections")
        val ids = HashSet<UUID>(rows.size)
        val entries = ArrayList<ConnectionObservation>(rows.size)
        for (element in rows) {
            checkpoint()
            val row = element as? JsonObject ?: fail("invalid_connections")
            val rawId = row.string("id")?.takeIf(UUID_SHAPE::matches) ?: fail("invalid_connection_id")
            val id = try { UUID.fromString(rawId) } catch (_: IllegalArgumentException) { fail("invalid_connection_id") }
            if (id == UUID(0, 0) || !ids.add(id)) fail("invalid_connection_id")

            // The native CMFA resolver may omit UID, or return a shared-UID
            // label: the independent Android verifier MUST confirm exact
            // installed singleton package identity even in the no-UID case.
            // Do not silently downgrade an explicitly malformed UID to absent.
            val uidField = row["uid"]
            val uid = row.integer("uid")?.takeIf { it in 1..Int.MAX_VALUE.toLong() }?.toInt()
            val candidate = row.string("application")?.takeIf {
                it.length <= MAX_NAME && PACKAGE.matches(it) &&
                    (uidField == null || uidField == JsonNull || uid != null)
            }
            val upload = row.counter("upload")
            val download = row.counter("download")
            val counters = if (upload != null && download != null) ConnectionCounters(upload, download) else null
            val destination = (row["destination"] as? JsonObject)?.let(::destination)
            val rule = (row["matchedRule"] as? JsonObject)?.let(::rule)
            val chain = (row["chain"] as? JsonObject)?.let(::chain)
            entries.add(ConnectionObservation(id, candidate, uid.takeIf { candidate != null },
                destination, rule, chain, counters))
        }
        checkpoint()
        // Go's bounded producer has an explicit coverage receipt. A complete
        // empty GO observation is legitimate; do not infer Rust's different
        // empty-response limitations or report incomplete zero as "no flows".
        return Parsed(entries, complete)
    }

    /** Bound UTF-8 bytes, nesting and structural tokens before materializing
     * a JSON tree. Native emits shallow fixed-shape rows. Check cancellation
     * while scanning even a long single string, without a second byte array.
     */
    private fun preflight(raw: String, checkpoint: () -> Unit) {
        if (raw.isEmpty()) fail("invalid_connections")
        if (raw.length > MAX_BODY_BYTES) fail("body_limit")
        var bytes = 0
        var depth = 0
        var structural = 0
        var quoted = false
        var escaped = false
        var i = 0
        var nextCheckpoint = 0
        while (i < raw.length) {
            if (i >= nextCheckpoint) {
                checkpoint()
                nextCheckpoint = i + 2048
            }
            val c = raw[i]
            when {
                c.code < 0x80 -> bytes++
                c.code < 0x800 -> bytes += 2
                c.isHighSurrogate() -> {
                    if (i + 1 >= raw.length || !raw[i + 1].isLowSurrogate()) fail("invalid_connections")
                    bytes += 4
                    // Supplementary characters can only appear in a JSON string.
                    if (!quoted || escaped) fail("invalid_connections")
                    i++
                }
                c.isLowSurrogate() -> fail("invalid_connections")
                else -> bytes += 3
            }
            if (bytes > MAX_BODY_BYTES) fail("body_limit")
            if (quoted) {
                if (escaped) escaped = false
                else if (c == '\\') escaped = true
                else if (c == '"') quoted = false
            } else if (c == '"') {
                quoted = true
            } else {
                when (c) {
                    '{', '[' -> { depth++; structural++ }
                    '}', ']' -> { depth--; structural++ }
                    ',', ':' -> structural++
                }
                if (depth > MAX_DEPTH || structural > MAX_STRUCTURAL) fail("body_limit")
                if (depth < 0) fail("invalid_connections")
            }
            i++
        }
        if (depth != 0 || quoted || escaped) fail("invalid_connections")
        checkpoint()
    }

    private fun JsonObject.string(key: String): String? =
        (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun JsonObject.integer(key: String): Long? =
        (get(key) as? JsonPrimitive)?.takeUnless { it.isString }?.longOrNull

    private fun JsonObject.counter(key: String): Long? {
        if (get(key) == null || get(key) == JsonNull) return null
        return integer(key)?.takeIf { it >= 0L } ?: fail("invalid_connection_counter")
    }

    private fun safeDomain(raw: String): String? {
        // Native Go already normalizes to ASCII DNS labels. No DNS lookup,
        // arbitrary URL, port, credential or reinterpretation of fake-IP.
        if (raw.length !in 1..253 || raw.any { it.code > 127 }) return null
        return raw.removeSuffix(".").lowercase(Locale.ROOT)
            .takeIf { it.length in 1..253 && it.split('.').all(DOMAIN_LABEL::matches) && !isIPv4(it) }
    }

    private fun isIPv4(value: String): Boolean {
        val parts = value.split('.')
        return parts.size == 4 && parts.all {
            it.length in 1..3 && it.all { c -> c in '0'..'9' } &&
                (it.length == 1 || it[0] != '0') && (it.toIntOrNull() ?: -1) in 0..255
        }
    }

    private fun destination(field: JsonObject): ConnectionDestination? {
        val raw = field.string("value") ?: return null
        return when (field.string("kind")) {
            "DOMAIN" -> safeDomain(raw)?.let { ConnectionDestination(ConnectionDestinationKind.DOMAIN, it) }
            "IPV4" -> raw.takeIf { it.length in 7..15 && it.all { c -> c in "0123456789." } }
                ?.let { ConnectionDestination(ConnectionDestinationKind.IPV4, it) }
            "IPV6" -> raw.takeIf { it.length in 2..45 && ':' in it &&
                it.all { c -> c in "0123456789abcdefABCDEF:." } }
                ?.let { ConnectionDestination(ConnectionDestinationKind.IPV6, it) }
            else -> null
        }
        // Shared domain model independently validates literal syntax again.
    }

    private fun rule(field: JsonObject): ConnectionRuleHit? {
        val type = field.string("type")?.takeIf { it in RULES } ?: return null
        val payload = if (type == "Domain" || type == "DomainSuffix")
            field.string("payload")?.let(::safeDomain) else null
        return ConnectionRuleHit(type, payload)
    }

    private fun chain(field: JsonObject): ConnectionActualChain? {
        // Producer order is always the actual upstream LEAF_FIRST. Do not
        // accept an invented ordering or present a subset as a full chain.
        if (field.string("order") != "LEAF_FIRST") return null
        val hops = field["hops"] as? JsonArray ?: return null
        if (hops.size !in 1..MAX_CHAIN) return null
        val names = ArrayList<String>(hops.size)
        for (hop in hops) {
            val name = (hop as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return null
            if (name.length !in 1..MAX_NAME || name.isBlank() || name.any {
                    Character.isISOControl(it) || Character.getType(it) == Character.FORMAT.toInt() ||
                        it in "/\\@?=#"
                } || !wellFormed(name)) return null
            names.add(name)
        }
        return ConnectionActualChain(names, ConnectionChainOrder.LEAF_FIRST)
    }

    private fun wellFormed(value: String): Boolean {
        var i = 0
        while (i < value.length) {
            val c = value[i++]
            if (c.isHighSurrogate()) {
                if (i >= value.length || !value[i++].isLowSurrogate()) return false
            } else if (c.isLowSurrogate()) return false
        }
        return true
    }

    private fun fail(code: String): Nothing = throw GoConnectionDetailsException(code)
}

/**
 * One ephemeral authorized local capture. The caller supplies the actual Go
 * bridge supplier (not a ranking receipt), monotonic elapsed clock, live
 * scope and package verifier. Single-flight/off-main-thread is enforced at
 * service/Bridge respectively; this adapter keeps no samples or history.
 */
internal class GoConnectionDetailsReader(
    private val readNative: () -> String?,
    private val elapsedNanos: () -> Long,
) {
    fun read(
        expected: ConnectionScope,
        trackingAvailable: Boolean,
        currentScope: () -> ConnectionScope?,
        previous: ActiveConnectionSnapshot?,
        verifyApplication: (String, Int?) -> Boolean,
        ensureActive: () -> Unit = {},
    ): ConnectionSnapshotResult {
        ensureActive()
        if (expected.engine != ConnectionEngine.GO || currentScope() != expected)
            return ConnectionSnapshotResult.Stale
        if (!trackingAvailable) return ConnectionSnapshotResult.Unsupported
        val started = System.nanoTime()
        fun checkpoint() {
            ensureActive()
            if (Thread.currentThread().isInterrupted) throw CancellationException("connection read interrupted")
            if (currentScope() != expected) throw GoConnectionDetailsException("engine_changed")
            if (System.nanoTime() - started >= TimeUnit.MILLISECONDS.toNanos(1900))
                throw GoConnectionDetailsException("timeout")
        }
        return try {
            checkpoint()
            val receipt = try { readNative() }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (_: LinkageError) { null }
                catch (_: Exception) { null }
            // Actual local receipt time in the same elapsed clock as previous
            // samples. Native wall-clock timestamp is never a rate input.
            val sampledAt = elapsedNanos()
            checkpoint()
            if (receipt == null || sampledAt < 0L) return ConnectionSnapshotResult.InvalidObservation
            val parsed = GoConnectionDetailsParser.parse(receipt, ::checkpoint)
            val token = ConnectionSampleToken(expected, UUID.randomUUID(), sampledAt)
            val current = currentScope()
            checkpoint()
            val result = ActiveConnectionSnapshot.create(
                token, current, GoConnectionDetailsParser.capabilities, parsed.complete, parsed.entries, previous,
            ) { name, uid ->
                checkpoint()
                val accepted = try { verifyApplication(name, uid) }
                    catch (cancelled: CancellationException) { throw cancelled }
                    catch (_: Exception) { throw GoConnectionDetailsException("verification_failed") }
                checkpoint()
                accepted
            }
            checkpoint()
            result
        } catch (failure: GoConnectionDetailsException) {
            // Never deliver a prior generation's error or successful sample.
            ensureActive()
            if (currentScope() != expected || failure.code == "engine_changed") ConnectionSnapshotResult.Stale
            else when (failure.code) {
                "too_many_connections", "body_limit" -> ConnectionSnapshotResult.LimitExceeded
                "invalid_connections", "invalid_connection_id", "invalid_connection_counter",
                "verification_failed" -> ConnectionSnapshotResult.InvalidObservation
                else -> throw failure
            }
        }
    }
}
