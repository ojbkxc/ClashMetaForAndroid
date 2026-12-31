package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.ConnectionChainOrder
import com.github.kr328.clash.core.model.ConnectionDestinationKind
import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionObservation
import com.github.kr328.clash.core.model.ConnectionSampleToken
import com.github.kr328.clash.core.model.ConnectionScope
import java.util.Calendar
import java.util.Date
import java.util.GregorianCalendar
import java.util.TimeZone
import java.util.Collections
import java.util.Locale
import java.util.UUID
import kotlinx.serialization.json.JsonObject

/**
 * Local, process-only deltas from one authenticated Rust tracker scope. The
 * owner creates exactly one active instance per durable scope + clear data epoch.
 * Never persist tracker IDs, UID, detailed connection labels or these marks.
 *
 * The first sample, an unobserved/reappearing connection, or a sample spanning
 * calendar days/time discontinuities is a baseline, NOT traffic in the new
 * bucket. Only consecutive observed positive increases are attributed. This
 * is always a partial observation, not a complete interface/session ledger.
 *
 * The owner serializes capture, prepare, durable batch write and confirm in
 * its existing generation/single-flight boundary; this class owns no timer,
 * socket, history database or authorization. A new scope/data epoch must be
 * activated in durable storage before constructing its new window. A failed
 * or ambiguous write leaves one exact pending batch; resolve/retry it with
 * the same durable idempotency token, never manufacture another delta.
 */
class RustTrafficDeltaWindow(
    internal val scope: ConnectionScope,
    internal val dataEpoch: UUID,
    private val zoneId: String,
    // Returned by the trusted durable activation receipt. Do not guess a
    // previously applied sequence or restart at one on the same lease.
    firstSequence: Long,
) {
    init {
        require(scope.engine == ConnectionEngine.RUST && zoneId.length in 1..64 &&
            firstSequence > 0L)
    }
    private val zone = exactZone(zoneId)
    enum class Dimension { APPLICATION, WEBSITE, NODE }

    data class Delta(val dimension: Dimension, val label: String, val upload: Long, val download: Long) {
        override fun toString() = "Delta($dimension,<redacted>)"
    }
    class Batch internal constructor(
        val scope: ConnectionScope,
        val dataEpoch: UUID,
        val sequence: Long,
        val capturedAtMillis: Long,
        val elapsedNanos: Long,
        val zoneId: String,
        entries: List<Delta>,
        val priorCapturedAtMillis: Long? = null,
        priorEntries: List<Delta> = emptyList(),
    ) {
        val entries: List<Delta> = Collections.unmodifiableList(entries.toList())
        val priorEntries: List<Delta> = Collections.unmodifiableList(priorEntries.toList())
        val partial: Boolean get() = true
        override fun toString() = "RustTrafficDeltaBatch(<redacted>)"
    }
    private data class Labels(val app: String, val site: String, val node: String)
    private data class Mark(val up: Long, val down: Long, val seen: UUID, val labels: Labels)
    private data class Day(val era: Int, val year: Int, val dayOfYear: Int)
    private data class Capture(val token: ConnectionSampleToken, val wall: Long, val day: Day)
    private data class Pending(
        val batch: Batch, val capture: Capture, val marks: Map<UUID, Mark>,
        val intermediate: Buffered?,
    )
    private data class Key(val dimension: Dimension, val label: String)
    private data class Counts(val up: Long, val down: Long)
    private data class Prior(val capturedAtMillis: Long, val counts: Map<Key, Counts>)
    private data class Buffered(val current: Map<Key, Counts>, val prior: Prior?)

    private var lastCapture: Capture? = null
    private var sequence = firstSequence - 1L
    private var marks: Map<UUID, Mark> = emptyMap()
    private var pending: Pending? = null
    // At most two de-identified calendar buckets for this foreground lease.
    private var accumulated = Buffered(emptyMap(), null)

    /** Retrieve only the current scope's exact retry object after an uncertain
     * persistence result. Recheck storage's data epoch before *every* write. */
    @Synchronized fun pendingBatch(currentScope: ConnectionScope?, currentDataEpoch: UUID): Batch? =
        pending?.takeIf { it.intermediate == null }?.batch?.takeIf { currentScope == scope && currentDataEpoch == dataEpoch }

    /**
     * Consume the same actual /connections document already sampled for the
     * foreground ranking/detail path, using its strict pinned parser. No
     * second HTTP read. The caller supplies independently rechecked scope,
     * clear epoch, capture clocks and verified local package/site/node
     * projections, and checkpoints cancellation before publishing the batch.
     *
     * siteForDomain must return only a verified bundled public-suffix
     * registrable domain or an approved catalogue service ID (not a host
     * fallback). verifyNode checks an exact approved current profile label,
     * never network/server inference. Unknown attribution is the empty string.
     * Malformed data, duplicate IDs, overflow, and stale samples do not alter
     * any durable or committed in-memory state.
     */
    @Synchronized internal fun prepare(
        token: ConnectionSampleToken,
        currentScope: ConnectionScope?,
        currentDataEpoch: UUID,
        capturedAtMillis: Long,
        document: JsonObject,
        verifyApplication: (String, Int?) -> Boolean,
        siteForDomain: (String) -> String?,
        verifyNode: (String) -> Boolean,
        checkpoint: () -> Unit = {},
        bufferOnly: Boolean = false,
    ): Batch? {
        if (pending != null || token.scope != scope || currentScope != scope ||
            currentDataEpoch != dataEpoch || capturedAtMillis !in 0..MAX_WALL_MILLIS ||
            sequence == Long.MAX_VALUE) return null
        val prior = lastCapture
        if (prior != null && (token.elapsedNanos <= prior.token.elapsedNanos ||
                token.sampleId == prior.token.sampleId || capturedAtMillis < prior.wall)) return null
        checkpoint()
        val parsed = RustConnectionDetailsParser.parse(document, checkpoint)
        val capture = Capture(token, capturedAtMillis, localDay(capturedAtMillis))
        val continuous = prior != null && prior.day == capture.day &&
            saneClockDelta(capturedAtMillis - prior.wall, token.elapsedNanos - prior.token.elapsedNanos)
        val nextSequence = sequence + 1
        val projected = HashMap<Pair<String, Int?>, Boolean>()
        val sites = HashMap<String, String>()
        val nodes = HashMap<String, Boolean>()
        val nextMarks = LinkedHashMap<UUID, Mark>()
        // Retain already observed increments after a flow closes, even when
        // it disappears before the next scheduled durable batch.
        val sameDay = prior?.day == capture.day
        // Existing accepted increments retain their original civil day.
        // A boundary affects new differences, not an already accepted total.
        val carried = if (!sameDay && accumulated.current.isNotEmpty()) {
            if (accumulated.prior != null) return null // never hold a third day
            Prior(requireNotNull(prior).wall, accumulated.current)
        } else accumulated.prior
        val base = if (sameDay) accumulated.current else emptyMap()
        var updated: MutableMap<Key, Counts>? = null
        var uploadSum = 0L
        var downloadSum = 0L
        val names = IntArray(Dimension.entries.size)
        // Previously seen but absent IDs are retained only as bounded
        // high-water marks. If they reappear, don't attribute the missing
        // interval. Current sample IDs always have priority on capacity.
        for (row in parsed.entries) {
            checkpoint()
            val now = row.counters ?: continue
            val labels = labels(row, projected, sites, nodes, verifyApplication, siteForDomain, verifyNode)
            val old = marks[row.id]
            nextMarks[row.id] = Mark(maxOf(old?.up ?: 0L, now.upload), maxOf(old?.down ?: 0L, now.download), token.sampleId, labels)
            if (!continuous || old == null || old.seen != prior?.token?.sampleId ||
                now.upload < old.up || now.download < old.down) continue
            val up = now.upload - old.up
            val down = now.download - old.down
            if (up == 0L && down == 0L) continue
            // Keep accepted totals immutable until the first positive delta.
            // Idle samples still advance the tracker baseline without copying buckets.
            val totals = updated ?: HashMap(base).also { copy ->
                updated = copy
                for ((key, counts) in base) {
                    if (key.label.isNotEmpty()) names[key.dimension.ordinal]++
                    if (key.dimension == Dimension.APPLICATION) {
                        uploadSum += counts.up
                        downloadSum += counts.down
                    }
                }
            }
            // Overflow means the entire receipt is invalid, not misleading
            // unequal dimension totals. Do not round or cap actual counts.
            if (Long.MAX_VALUE - uploadSum < up || Long.MAX_VALUE - downloadSum < down) return null
            uploadSum += up
            downloadSum += down
            fun add(dimension: Dimension, previous: String, current: String) {
                // No backfill of a changed late app identity or uncertain
                // website/leaf attribution over the elapsed interval.
                var key = Key(dimension, current.takeIf { it == previous }.orEmpty())
                // One unknown bucket fits in the 4096 rows per dimension
                // even when every poll sees a completely different set.
                if (key.label.isNotEmpty() && key !in totals) {
                    if (names[dimension.ordinal] >= MAX_NAMES_PER_DIMENSION) key = Key(dimension, "")
                    else names[dimension.ordinal]++
                }
                val p = totals[key] ?: Counts(0, 0)
                totals[key] = Counts(p.up + up, p.down + down)
            }
            add(Dimension.APPLICATION, old.labels.app, labels.app)
            add(Dimension.WEBSITE, old.labels.site, labels.site)
            add(Dimension.NODE, old.labels.node, labels.node)
        }
        // Keep recent retired high-water marks within a hard bound. Missing
        // or malformed counters never become an observation of zero traffic.
        for ((id, mark) in marks) {
            if (nextMarks.size >= MAX_MARKS) break
            nextMarks.putIfAbsent(id, mark)
        }
        val totals = updated ?: base
        fun entries(counts: Map<Key, Counts>): List<Delta> = counts.map { (key, count) ->
            Delta(key.dimension, key.label, count.up, count.down)
        }.sortedWith(compareBy<Delta> { it.dimension.ordinal }.thenBy { it.label })
        val rows = if (bufferOnly) emptyList() else entries(totals)
        val priorRows = if (bufferOnly || carried == null) emptyList() else entries(carried.counts)
        checkpoint()
        val batch = Batch(scope, dataEpoch, nextSequence, capturedAtMillis, token.elapsedNanos, zoneId, rows,
            carried?.capturedAtMillis?.takeUnless { bufferOnly }, priorRows)
        pending = Pending(batch, capture, nextMarks, Buffered(totals, carried).takeIf { bufferOnly })
        return batch
    }

    /** Called only by the core same-response adapter before returning an
     * unpublished batch to its single-flight owner. A final cancellation or
     * generation recheck must not leave a stale capture available to write.
     * Never use this for an already published/attempted durable batch. */
    @Synchronized internal fun discardUnpublished(batch: Batch) {
        if (pending?.batch === batch) pending = null
    }

    /** Consume a single intermediate observation. It can never confirm a
     * durable batch or advance its sequence. Caller holds the view permit. */
    @Synchronized fun acceptObservation(
        currentScope: ConnectionScope, currentDataEpoch: UUID, nextSequence: Long, issuedElapsedMs: Long,
    ): Boolean {
        val p = pending ?: return false
        val totals = p.intermediate ?: return false
        if (currentScope != scope || currentDataEpoch != dataEpoch || nextSequence != p.batch.sequence ||
            p.batch.elapsedNanos / 1_000_000L < issuedElapsedMs) return false
        accumulated = totals
        marks = p.marks
        lastCapture = p.capture
        pending = null
        return true
    }

    /** Acknowledge only after the storage transaction readback proves this
     * exact pending batch applied (or was already applied under the scope
     * and data epoch). Do not call on rejection or unconfirmed persistence. */
    @Synchronized fun confirm(
        batch: Batch,
        currentScope: ConnectionScope?,
        currentDataEpoch: UUID,
        appliedSequence: Long,
    ): Boolean {
        val p = pending ?: return false
        if (currentScope != scope || currentDataEpoch != dataEpoch ||
            p.intermediate != null || p.batch !== batch || appliedSequence != batch.sequence) return false
        accumulated = Buffered(emptyMap(), null)
        sequence = batch.sequence
        marks = p.marks
        lastCapture = p.capture
        pending = null
        return true
    }

    private fun labels(
        row: ConnectionObservation,
        apps: MutableMap<Pair<String, Int?>, Boolean>,
        sites: MutableMap<String, String>,
        nodes: MutableMap<String, Boolean>,
        verifyApplication: (String, Int?) -> Boolean,
        siteForDomain: (String) -> String?,
        verifyNode: (String) -> Boolean,
    ): Labels {
        val app = row.applicationCandidate?.takeIf {
            row.uid != null && it.length <= MAX_LABEL && PACKAGE.matches(it)
        }?.let { name ->
            val key = name to row.uid
            val confirmed = apps[key] ?: (apps.size < MAX_PACKAGE_CHECKS &&
                verifyApplication(name, row.uid).also { apps[key] = it })
            name.takeIf { confirmed }
        }.orEmpty()
        val domain = row.destination?.takeIf { it.kind == ConnectionDestinationKind.DOMAIN }?.value
        val site = domain?.let { host ->
            sites[host] ?: (siteForDomain(host)?.takeIf { siteLabel(host, it) }.orEmpty())
                .also { sites[host] = it }
        }.orEmpty()
        val leaf = row.chain?.takeIf { it.order == ConnectionChainOrder.LEAF_FIRST }
            ?.hops?.firstOrNull()?.takeIf(::safeLeaf)
        val node = leaf?.takeIf { name ->
            nodes.getOrPut(name) { verifyNode(name) }
        }.orEmpty()
        return Labels(app, site, node)
    }

    private fun siteLabel(host: String, label: String): Boolean {
        if (label.length !in 1..MAX_LABEL || label != label.lowercase(Locale.ROOT)) return false
        if (SERVICE.matches(label)) return true // supplied by verified catalogue resolver only
        if (!label.contains('.') || !label.substringAfterLast('.').any { it in 'a'..'z' } ||
            label.split('.').any { !DOMAIN_LABEL.matches(it) }) return false
        return host == label || host.endsWith(".$label")
    }

    private fun safeLeaf(name: String): Boolean =
        name.length in 1..MAX_LABEL && name.isNotBlank() && name == name.trim() &&
            name.toByteArray(Charsets.UTF_8).let { it.size <= 256 && it.toString(Charsets.UTF_8) == name } &&
            name.any { it.isLetter() } && name.none {
                Character.isISOControl(it) || Character.getType(it) == Character.FORMAT.toInt() ||
                    it == '\ufffd' || it in "/\\@?=#:%[]"
            }

    // java.time requires API 26, while the app's current minSdk is 21.
    // Use the trusted lease's fixed calendar basis, not the device's mutable
    // default time zone or Calendar's locale-dependent non-Gregorian choices.
    private fun localDay(millis: Long): Day = GregorianCalendar(zone, Locale.ROOT).apply {
        gregorianChange = Date(Long.MIN_VALUE)
        timeInMillis = millis
    }.let { Day(it.get(Calendar.ERA), it.get(Calendar.YEAR), it.get(Calendar.DAY_OF_YEAR)) }

    private fun saneClockDelta(wallMillis: Long, monotonicNanos: Long): Boolean {
        val monotonicMillis = monotonicNanos / 1_000_000L
        // Both are nonnegative, no overflow in subtraction. Avoid attributing
        // intervals after a substantial wall clock adjustment.
        return if (wallMillis >= monotonicMillis) wallMillis - monotonicMillis <= MAX_CLOCK_SKEW_MS
        else monotonicMillis - wallMillis <= MAX_CLOCK_SKEW_MS
    }

    companion object {
        private const val MAX_NAMES_PER_DIMENSION = 4095
        private const val MAX_MARKS = 8192 // double one 4096-row tracker response
        private const val MAX_LABEL = 128
        private const val MAX_PACKAGE_CHECKS = 128
        private const val MAX_CLOCK_SKEW_MS = 2_000L
        private const val MAX_WALL_MILLIS = 253402300799999L // 9999-12-31 UTC
        private val FIXED_ZONE = Regex("(?:GMT|UTC|UT)?([+-])([0-9]{2}):([0-9]{2})")

        /** TimeZone.getTimeZone silently falls back to GMT on an unknown ID.
         * Require a known exact ID or explicitly validated fixed offset. */
        private fun exactZone(id: String): TimeZone {
            if (TimeZone.getAvailableIDs().contains(id)) return TimeZone.getTimeZone(id)
            val fixed = FIXED_ZONE.matchEntire(id) ?: throw IllegalArgumentException("invalid calendar basis")
            val hours = fixed.groupValues[2].toInt()
            val minutes = fixed.groupValues[3].toInt()
            require(hours <= 18 && minutes < 60 && (hours != 18 || minutes == 0)) { "invalid calendar basis" }
            val offset = (hours * 60 + minutes) * 60_000 * if (fixed.groupValues[1] == "-") -1 else 1
            return java.util.SimpleTimeZone(offset, id)
        }

        private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)+")
        private val DOMAIN_LABEL = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
        private val SERVICE = Regex("service:[a-z0-9][a-z0-9_-]{0,63}")
    }
}
