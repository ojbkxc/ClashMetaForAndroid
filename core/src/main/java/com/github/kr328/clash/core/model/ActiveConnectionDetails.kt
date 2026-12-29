package com.github.kr328.clash.core.model

import java.math.BigInteger
import java.net.IDN
import java.util.Collections
import java.util.Locale
import java.util.UUID

/**
 * Process-local, read-only observations of connections that were active at sampling time.
 * This is deliberately NOT the existing aggregated traffic ranking, a history or a
 * session meter. The service adapter must verify the same ready owner/profile before
 * and after reading a producer; the constructors here cannot establish that fact.
 *
 * No raw JSON, paths, UID, credentials or mutable controller handle are exposed.
 * Sensitive *display* fields are for the local, authorized connection screen only;
 * never log, persist, export to diagnostics or provide them to a remote AI.
 */
enum class ConnectionEngine { GO, RUST }

data class ConnectionScope(
    val engine: ConnectionEngine,
    val profileId: UUID,
    /** Unique to this service process/owner; integer generations can recur after restart. */
    val ownerEpoch: UUID,
    val generation: Long,
) {
    init { require(generation > 0) }
    override fun toString() = "ConnectionScope(<redacted>)"
}

data class ConnectionSampleToken(
    val scope: ConnectionScope,
    /** A fresh ID for each actual sample; never derive from profile or row count. */
    val sampleId: UUID,
    /** Actual monotonic sample time, in the same process clock as all compared samples. */
    val elapsedNanos: Long,
) {
    init { require(elapsedNanos >= 0) }
    override fun toString() = "ConnectionSampleToken(<redacted>)"
}

/** Available only when the adapter has verified the actual producer supports these fields.
 * The existing ranking projection has no per-connection ID: it cannot implement this API. */
data class ConnectionDetailCapabilities(
    val stableIds: Boolean,
    val application: Boolean,
    val destination: Boolean,
    val matchedRule: Boolean,
    val actualChain: Boolean,
    val counters: Boolean,
) {
    companion object {
        val UNSUPPORTED = ConnectionDetailCapabilities(false, false, false, false, false, false)
    }
}

enum class ConnectionFieldState { OBSERVED, UNKNOWN, UNSUPPORTED }

class ConnectionField<T> private constructor(
    val state: ConnectionFieldState,
    val value: T?,
) {
    companion object {
        fun <T> of(supported: Boolean, value: T?): ConnectionField<T> = when {
            !supported -> ConnectionField(ConnectionFieldState.UNSUPPORTED, null)
            value == null -> ConnectionField(ConnectionFieldState.UNKNOWN, null)
            else -> ConnectionField(ConnectionFieldState.OBSERVED, value)
        }
    }
    override fun toString() = "ConnectionField($state)"
}

enum class ConnectionDestinationKind { DOMAIN, IPV4, IPV6 }
data class ConnectionDestination(val kind: ConnectionDestinationKind, val value: String) {
    override fun toString() = "ConnectionDestination($kind,<redacted>)"
}

/** Producer must report the actual match, not a prospective match from static configuration.
 * A missing/invalid payload is omitted; a known rule kind can still be shown. */
data class ConnectionRuleHit(val type: String, val payload: String?) {
    override fun toString() = "ConnectionRuleHit(<redacted>)"
}

/** Ordering reported by the producer, NOT inferred from selected proxy or group labels. */
enum class ConnectionChainOrder { LEAF_FIRST, ROOT_FIRST, UNKNOWN }
class ConnectionActualChain(hops: List<String>, val order: ConnectionChainOrder) {
    // Bound the copy even if a malformed producer supplies far too many hops.
    // The extra sentinel-sized element makes the entire chain unknown (never truncate).
    val hops: List<String> = Collections.unmodifiableList(hops.take(9))
    override fun toString() = "ConnectionActualChain(<redacted>)"
}

data class ConnectionCounters(val upload: Long, val download: Long) {
    init { require(upload >= 0L && download >= 0L) }
    val total: Long get() = if (Long.MAX_VALUE - upload < download) Long.MAX_VALUE else upload + download
}

enum class ConnectionRateState { OBSERVED, UNKNOWN, COUNTER_RESET, UNSUPPORTED }
data class ConnectionRate(val state: ConnectionRateState, val uploadPerSecond: Long?, val downloadPerSecond: Long?) {
    companion object {
        fun absent(supported: Boolean) = ConnectionRate(
            if (supported) ConnectionRateState.UNKNOWN else ConnectionRateState.UNSUPPORTED, null, null,
        )
    }
}

/** Candidate supplied by trusted engine projection; app identity still requires verifier.
 * No inference of destination from fake-IP, selected node from group or rule from mode. */
class ConnectionObservation(
    val id: UUID,
    val applicationCandidate: String? = null,
    val uid: Int? = null,
    val destination: ConnectionDestination? = null,
    val matchedRule: ConnectionRuleHit? = null,
    val chain: ConnectionActualChain? = null,
    val counters: ConnectionCounters? = null,
) {
    override fun toString() = "ConnectionObservation(<redacted>)"
}

class ActiveConnectionRow internal constructor(
    val id: UUID,
    val application: ConnectionField<String>,
    val destination: ConnectionField<ConnectionDestination>,
    val matchedRule: ConnectionField<ConnectionRuleHit>,
    val chain: ConnectionField<ConnectionActualChain>,
    val counters: ConnectionField<ConnectionCounters>,
    val rate: ConnectionRate,
) {
    override fun toString() = "ActiveConnectionRow(<redacted>)"
}

data class ConnectionPageCursor(val token: ConnectionSampleToken, val offset: Int) {
    override fun toString() = "ConnectionPageCursor(<redacted>)"
}

sealed class ActiveConnectionsPage {
    class Available(
        val token: ConnectionSampleToken,
        val rows: List<ActiveConnectionRow>,
        /** Count in this bounded sample, never a count of all flows when incomplete. */
        val observedCount: Int,
        val complete: Boolean,
        val next: ConnectionPageCursor?,
    ) : ActiveConnectionsPage() {
        override fun toString() = "ActiveConnectionsPage.Available(<redacted>)"
    }
    object Stale : ActiveConnectionsPage()
    object InvalidCursor : ActiveConnectionsPage()
}

sealed class ConnectionSnapshotResult {
    class Available(val snapshot: ActiveConnectionSnapshot) : ConnectionSnapshotResult() {
        override fun toString() = "ConnectionSnapshotResult.Available(<redacted>)"
    }
    object Unsupported : ConnectionSnapshotResult()
    object Stale : ConnectionSnapshotResult()
    object InvalidObservation : ConnectionSnapshotResult()
    object LimitExceeded : ConnectionSnapshotResult()
}

/** One ephemeral sample; a caller may keep at most this and the previous current sample
 * to derive rates. Release them on exit/reload/disconnect. No history/cache is maintained
 * here. All pages must read from this *same* sample, not a fresh reordered native read.
 */
class ActiveConnectionSnapshot private constructor(
    val token: ConnectionSampleToken,
    val complete: Boolean,
    private val rows: List<ActiveConnectionRow>,
) {
    companion object {
        const val MAX_OBSERVATIONS = 4096
        const val MAX_PAGE_ROWS = 32
        const val MAX_PAGE_ESTIMATED_BYTES = 96 * 1024
        const val MAX_SAMPLE_ESTIMATED_BYTES = 4 * 1024 * 1024
        private const val MAX_PACKAGE_CHECKS = 128
        private const val MAX_LABEL = 128
        private const val MAX_CHAIN = 8
        private val NANO = BigInteger.valueOf(1_000_000_000L)
        private val MAX_LONG = BigInteger.valueOf(Long.MAX_VALUE)
        private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)*")
        private val DOMAIN_LABEL = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
        // Types are bounded codes from the engine, not an arbitrary expression or config.
        private val RULE_TYPE = Regex("[A-Za-z][A-Za-z0-9_-]{0,31}")
        private val RULE_KINDS = setOf(
            "DOMAIN", "DOMAINSUFFIX", "DOMAINKEYWORD", "DOMAINREGEX", "GEOSITE", "GEOIP",
            "IPCIDR", "IPCIDR6", "IPSOURCECIDR", "SRCIPCIDR", "SRCGEOIP", "IPASN",
            "SRCIPASN", "PROCESSNAME", "PROCESSPATH", "UID", "NETWORK", "SRCPORT",
            "DSTPORT", "INPORT", "INTYPE", "INUSER", "INNAME", "RULESET", "AND", "OR",
            "NOT", "SUBRULE", "SUBRULES", "MATCH", "FINAL", "DSCP",
            "DOMAINWILDCARD", "IPSUFFIX", "SRCIPSUFFIX", "PROCESSNAMEREGEX", "PROCESSPATHREGEX",
            "PROCESSNAMEWILDCARD", "PROCESSPATHWILDCARD", "REMATCHNAME",
        )

        /**
         * The token scope and [currentScope] are independently measured by the owning
         * service before and after native sampling. The caller must then recheck scope
         * before delivering any page. On a stale capture, no candidate is inspected.
         * [previous] must be from the same owner/profile/load generation. No rates are
         * estimated for newly observed ids, missing counters, or reset counters.
         */
        fun create(
            token: ConnectionSampleToken,
            currentScope: ConnectionScope?,
            capabilities: ConnectionDetailCapabilities,
            producerComplete: Boolean,
            observations: List<ConnectionObservation>,
            previous: ActiveConnectionSnapshot? = null,
            verifyApplication: (String, Int?) -> Boolean,
        ): ConnectionSnapshotResult {
            if (currentScope != token.scope) return ConnectionSnapshotResult.Stale
            if (!capabilities.stableIds) return ConnectionSnapshotResult.Unsupported
            if (observations.size > MAX_OBSERVATIONS) return ConnectionSnapshotResult.LimitExceeded
            val seen = HashSet<UUID>(observations.size)
            // Reject duplicate identities rather than aggregating them or hiding one.
            for (entry in observations) if (!seen.add(entry.id)) return ConnectionSnapshotResult.InvalidObservation

            val before = previous?.takeIf {
                it.token.scope == token.scope && it.token.sampleId != token.sampleId &&
                    it.token.elapsedNanos < token.elapsedNanos
            }
            val priorById = before?.rows?.associateBy { it.id }.orEmpty()
            val interval = before?.let { token.elapsedNanos - it.token.elapsedNanos }
            val verified = HashMap<Pair<String, Int?>, Boolean>()
            var complete = producerComplete
            var estimate = 256
            val output = ArrayList<ActiveConnectionRow>(observations.size)
            for (entry in observations) {
                val candidate = entry.applicationCandidate?.takeIf { it.length <= MAX_LABEL && PACKAGE.matches(it) }
                val uid = entry.uid?.takeIf { it > 0 }
                val application = if (capabilities.application && candidate != null) {
                    val key = candidate to uid
                    val accepted = verified[key] ?: if (verified.size < MAX_PACKAGE_CHECKS) {
                        // Adapter handles real singleton package/UID verification.
                        // It must propagate cancellation/errors rather than false attribution.
                        verifyApplication(candidate, uid).also { verified[key] = it }
                    } else {
                        complete = false
                        false
                    }
                    candidate.takeIf { accepted }
                } else null
                val destination = if (capabilities.destination) entry.destination?.let(::safeDestination) else null
                val rule = if (capabilities.matchedRule) entry.matchedRule?.let(::safeRule) else null
                val chain = if (capabilities.actualChain) entry.chain?.let(::safeChain) else null
                val counters = entry.counters.takeIf { capabilities.counters }
                val row = ActiveConnectionRow(
                    entry.id,
                    ConnectionField.of(capabilities.application, application),
                    ConnectionField.of(capabilities.destination, destination),
                    ConnectionField.of(capabilities.matchedRule, rule),
                    ConnectionField.of(capabilities.actualChain, chain),
                    ConnectionField.of(capabilities.counters, counters),
                    rate(counters, priorById[entry.id]?.counters?.value, interval, capabilities.counters),
                )
                estimate += estimatedBytes(row)
                if (estimate > MAX_SAMPLE_ESTIMATED_BYTES) return ConnectionSnapshotResult.LimitExceeded
                output.add(row)
            }
            // Stable, deterministic order: use immutable per-connection id, not changing
            // counters. Subsequent samples and pages cannot jump due to rate updates.
            output.sortBy { it.id }
            return ConnectionSnapshotResult.Available(ActiveConnectionSnapshot(token, complete, output))
        }

        private fun rate(
            current: ConnectionCounters?, previous: ConnectionCounters?, interval: Long?, supported: Boolean,
        ): ConnectionRate {
            if (!supported || current == null || previous == null || interval == null || interval <= 0L) {
                return ConnectionRate.absent(supported)
            }
            if (current.upload < previous.upload || current.download < previous.download) {
                return ConnectionRate(ConnectionRateState.COUNTER_RESET, null, null)
            }
            fun perSecond(delta: Long): Long = BigInteger.valueOf(delta).multiply(NANO)
                .divide(BigInteger.valueOf(interval)).min(MAX_LONG).toLong()
            return ConnectionRate(ConnectionRateState.OBSERVED,
                perSecond(current.upload - previous.upload), perSecond(current.download - previous.download))
        }

        private fun safeLabel(value: String): Boolean =
            value.length in 1..MAX_LABEL && value.isNotBlank() && value.none {
                Character.isISOControl(it) || Character.getType(it) == Character.FORMAT.toInt() ||
                    it in "/\\@?=#"
            } && !value.contains("://")

        private fun safeChain(chain: ConnectionActualChain): ConnectionActualChain? =
            // A partial/truncated chain cannot be labelled the actual complete chain.
            chain.takeIf { it.hops.size in 1..MAX_CHAIN && it.hops.all(::safeLabel) &&
                it.order != ConnectionChainOrder.UNKNOWN }

        private fun safeRule(rule: ConnectionRuleHit): ConnectionRuleHit? {
            if (!RULE_TYPE.matches(rule.type)) return null
            // Host payload only when the producer explicitly supplies a domain match;
            // no raw regex, logical expression, provider path, process path or arbitrary credentials.
            val canonicalType = rule.type.replace("-", "").replace("_", "").uppercase(Locale.ROOT)
            if (canonicalType !in RULE_KINDS) return null
            val payload = when (canonicalType) {
                "DOMAIN", "DOMAINSUFFIX" -> rule.payload?.let { safeDomain(it) }
                else -> null
            }
            return ConnectionRuleHit(rule.type, payload)
        }

        private fun safeDestination(destination: ConnectionDestination): ConnectionDestination? =
            when (destination.kind) {
                ConnectionDestinationKind.DOMAIN -> safeDomain(destination.value)
                ConnectionDestinationKind.IPV4 -> destination.value.takeIf(::isIPv4)
                ConnectionDestinationKind.IPV6 -> destination.value.takeIf(::isIPv6)?.lowercase(Locale.ROOT)
            }?.let { ConnectionDestination(destination.kind, it) }

        private fun safeDomain(raw: String): String? {
            if (raw.length !in 1..253 || raw.any { it.isWhitespace() || it in "/\\@:#?%[]=\u0000" ||
                    Character.isISOControl(it) || Character.getType(it) == Character.FORMAT.toInt() }) return null
            return try {
                val ascii = IDN.toASCII(raw.removeSuffix("."), IDN.USE_STD3_ASCII_RULES).lowercase(Locale.ROOT)
                ascii.takeIf { it.length in 1..253 && it.split('.').all(DOMAIN_LABEL::matches) }
            } catch (_: IllegalArgumentException) { null }
        }

        /** Literal-only validation; deliberately never resolve or infer an address. */
        private fun isIPv4(value: String): Boolean {
            if (value.length !in 7..15) return false
            val parts = value.split('.')
            return parts.size == 4 && parts.all { p ->
                p.length in 1..3 && p.all { it in '0'..'9' } &&
                    (p.length == 1 || p[0] != '0') &&
                    (p.toIntOrNull() ?: -1) in 0..255
            }
        }

        private fun isIPv6(value: String): Boolean {
            if (value.length !in 2..45 || ':' !in value ||
                value.any { it !in "0123456789abcdefABCDEF:." }) return false
            val compressed = "::" in value
            val halves = value.split("::")
            if (halves.size != if (compressed) 2 else 1) return false
            val parts = halves.flatMap { if (it.isEmpty()) emptyList() else it.split(':') }
            var groups = 0
            for ((index, part) in parts.withIndex()) {
                if ('.' in part) {
                    if (index != parts.lastIndex || !value.endsWith(part) || !isIPv4(part)) return false
                    groups += 2
                } else {
                    if (part.length !in 1..4 || part.any { it !in "0123456789abcdefABCDEF" }) return false
                    groups++
                }
            }
            return if (compressed) groups < 8 else groups == 8
        }

        // Conservative admission/page estimate: allow six bytes per UTF-16 code unit
        // for future JSON escaping plus fixed envelope/field overhead. This is not
        // an Android parcel size proof; service transport must verify actual bytes.
        internal fun estimatedBytes(row: ActiveConnectionRow): Int {
            val textUnits = (row.application.value?.length ?: 0) +
                (row.destination.value?.value?.length ?: 0) +
                (row.matchedRule.value?.type?.length ?: 0) +
                (row.matchedRule.value?.payload?.length ?: 0) +
                (row.chain.value?.hops?.sumOf { it.length } ?: 0)
            // Lower fixed per-row envelope for local bounded samples; page adds its own overhead.
            return 416 + 6 * textUnits
        }
    }

    fun page(
        currentScope: ConnectionScope?,
        cursor: ConnectionPageCursor? = null,
        pageSize: Int = MAX_PAGE_ROWS,
    ): ActiveConnectionsPage {
        if (currentScope != token.scope || (cursor != null && cursor.token != token)) {
            return ActiveConnectionsPage.Stale
        }
        val offset = cursor?.offset ?: 0
        if (offset < 0 || offset > rows.size || pageSize !in 1..MAX_PAGE_ROWS) {
            return ActiveConnectionsPage.InvalidCursor
        }
        var index = offset
        var bytes = 256
        val page = ArrayList<ActiveConnectionRow>(minOf(pageSize, rows.size - offset))
        while (index < rows.size && page.size < pageSize) {
            val row = rows[index]
            val estimate = estimatedBytes(row)
            if (bytes + estimate > MAX_PAGE_ESTIMATED_BYTES) break
            page.add(row)
            bytes += estimate
            index++
        }
        return ActiveConnectionsPage.Available(token, Collections.unmodifiableList(page), rows.size, complete,
            ConnectionPageCursor(token, index).takeIf { index < rows.size })
    }

    override fun toString() = "ActiveConnectionSnapshot(<redacted>)"
}
