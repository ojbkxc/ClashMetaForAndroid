package com.github.kr328.clash.core

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import java.util.Calendar
import java.util.Collections
import java.util.GregorianCalendar
import java.util.Locale
import java.util.TimeZone
import java.util.UUID

/**
 * Bounded process-only high-water marks for one durable GO owner/profile/clear
 * epoch. The native source includes all positive bounded cumulative rows,
 * including settled short flows; it is not a sequence of active-flow samples.
 * Never persist these raw keys/UIDs, nor expose them to Binder or diagnostics.
 * The existing foreground sampler owns cadence and all actual durability.
 */
class GoTrafficDeltaWindow(
    internal val scope: ConnectionScope,
    internal val dataEpoch: UUID,
    private val zoneId: String,
    firstSequence: Long,
) {
    init {
        require(scope.engine == ConnectionEngine.GO && firstSequence > 0 &&
            zoneId.length in 1..128 && (zoneId == "UTC" || zoneId.contains('/')) &&
            TimeZone.getAvailableIDs().contains(zoneId))
    }
    private val zone = TimeZone.getTimeZone(zoneId)
    enum class Dimension { APPLICATION, WEBSITE, NODE }

    data class Delta(val dimension: Dimension, val label: String, val upload: Long, val download: Long) {
        override fun toString() = "GoTrafficDelta(<redacted>)"
    }
    class Batch internal constructor(
        val scope: ConnectionScope, val dataEpoch: UUID, val sequence: Long,
        val capturedAtMillis: Long, val elapsedNanos: Long, val zoneId: String,
        entries: List<Delta>,
    ) {
        val entries: List<Delta> = Collections.unmodifiableList(entries.toList())
        val partial: Boolean get() = true
        override fun toString() = "GoTrafficDeltaBatch(<redacted>)"
    }

    private data class Mark(val up: Long, val down: Long, val verifiedLabel: String, val present: Boolean)
    private data class Day(val era: Int, val year: Int, val day: Int)
    private data class Capture(
        val serial: Long, val nativeSequence: Long, val startedAt: Long,
        val complete: Boolean, val wall: Long, val elapsed: Long, val day: Day,
    )
    private data class Pending(val batch: Batch, val capture: Capture, val marks: Map<GoHistoryKey, Mark>)
    private data class LabelKey(val dimension: Dimension, val label: String)

    private var sequence = firstSequence - 1
    private var last: Capture? = null
    private var marks: Map<GoHistoryKey, Mark> = emptyMap()
    private var pending: Pending? = null

    /** Return exactly the same pending object while a write is unsettled.
     * A new capture cannot advance source marks until durable readback. */
    @Synchronized fun pendingBatch(currentScope: ConnectionScope?, currentDataEpoch: UUID): Batch? =
        pending?.batch?.takeIf { currentScope == scope && currentDataEpoch == dataEpoch }

    @Synchronized internal fun prepare(
        currentScope: ConnectionScope?, currentDataEpoch: UUID,
        wall: Long, elapsed: Long, sample: GoHistorySample,
        verifyApplication: (String, Int?) -> Boolean,
        siteForDomain: (String) -> String?,
        verifyNode: (String) -> Boolean,
        checkpoint: () -> Unit,
    ): Batch? {
        if (pending != null || currentScope != scope || currentDataEpoch != dataEpoch ||
            sequence == Long.MAX_VALUE || wall !in 0..GoTrafficHistoryParser.MAX_WALL || elapsed < 0 ||
            sample.serial <= 0 || sample.sequence <= 0 || sample.startedAt !in 0..GoTrafficHistoryParser.MAX_WALL ||
            sample.sampledAt !in sample.startedAt..GoTrafficHistoryParser.MAX_WALL ||
            distance(wall, sample.sampledAt) > MAX_CLOCK_SKEW_MS || sample.rows.size > GoTrafficHistoryParser.MAX_ROWS) return null
        val prior = last
        if (prior != null && (elapsed <= prior.elapsed || wall < prior.wall || sample.serial < prior.serial)) return null
        val sameSession = prior != null && sample.serial == prior.serial
        if (sameSession && (sample.sequence <= prior!!.nativeSequence || sample.startedAt != prior.startedAt)) return null
        val capture = Capture(sample.serial, sample.sequence, sample.startedAt, sample.complete, wall, elapsed, localDay(wall))
        // No invented midnight split or attribution after a wall-clock jump.
        val continuous = sameSession && prior!!.day == capture.day &&
            distance(wall - prior.wall, (elapsed - prior.elapsed) / 1_000_000L) <= MAX_CLOCK_SKEW_MS
        val old = if (sameSession) marks else emptyMap()
        val next = LinkedHashMap<GoHistoryKey, Mark>()
        for ((key, mark) in old) next[key] = mark.copy(present = false)
        val totals = HashMap<LabelKey, GoHistoryCounts>()
        val axis = Array(3) { GoHistoryCounts(0, 0) }
        var ambiguous = !continuous || old.any { (key, mark) -> mark.present && key !in sample.rows }
        for ((key, value) in sample.rows) {
            checkpoint()
            val previous = old[key]
            val label = verified(key, verifyApplication, siteForDomain, verifyNode)
            // A counter reset/omission is not an instruction to lower the HWM.
            val up = maxOf(previous?.up ?: 0L, value.up)
            val down = maxOf(previous?.down ?: 0L, value.down)
            next[key] = Mark(up, down, label, true)
            if (next.size > GoTrafficHistoryParser.MAX_ROWS) return null
            if (!continuous) continue
            if (previous != null && (!previous.present || value.up < previous.up || value.down < previous.down)) {
                ambiguous = true
                continue
            }
            // The native full positive projection uses stable bucket identities.
            // If prior coverage was partial, a new identity cannot safely be
            // assumed zero: baseline the ambiguous interval instead.
            if (previous == null && prior?.complete != true) {
                ambiguous = true
                continue
            }
            val deltaUp = value.up - (previous?.up ?: 0L)
            val deltaDown = value.down - (previous?.down ?: 0L)
            if (deltaUp == 0L && deltaDown == 0L) continue
            // New/changed verification cannot backfill the elapsed interval.
            val projected = label.takeIf { previous?.verifiedLabel == it }.orEmpty()
            val bucket = LabelKey(key.dimension, projected)
            val delta = GoHistoryCounts(deltaUp, deltaDown)
            totals[bucket] = GoTrafficHistoryParser.add(totals[bucket] ?: GoHistoryCounts(0L, 0L), delta)
            axis[key.dimension.ordinal] = GoTrafficHistoryParser.add(axis[key.dimension.ordinal], delta)
        }
        // If any raw axis regresses/disappears or conservation is lost, do
        // not selectively invent a reconciled total. Drop the entire interval
        // and retain bounded high-water marks after the same durable ACK.
        val entries = if (ambiguous || axis.any { it != axis[0] }) emptyList() else totals.map { (key, count) ->
            Delta(key.dimension, key.label, count.up, count.down)
        }.sortedWith(compareBy<Delta> { it.dimension.ordinal }.thenBy { it.label })
        checkpoint()
        val batch = Batch(scope, dataEpoch, sequence + 1, wall, elapsed, zoneId, entries)
        pending = Pending(batch, capture, next)
        return batch
    }

    @Synchronized internal fun discardUnpublished(batch: Batch) {
        if (pending?.batch === batch) pending = null
    }

    /** Only actual durable APPLIED/ALREADY_APPLIED readback for this exact
     * object and existing lease can advance committed in-memory marks. */
    @Synchronized fun confirm(
        batch: Batch, currentScope: ConnectionScope?, currentDataEpoch: UUID,
        appliedSequence: Long,
    ): Boolean {
        val p = pending ?: return false
        if (p.batch !== batch || currentScope != scope || currentDataEpoch != dataEpoch ||
            appliedSequence != batch.sequence) return false
        sequence = batch.sequence
        marks = p.marks
        last = p.capture
        pending = null
        return true
    }

    private fun verified(
        key: GoHistoryKey, app: (String, Int?) -> Boolean,
        site: (String) -> String?, node: (String) -> Boolean,
    ): String {
        if (key.name.isEmpty()) return ""
        return when (key.dimension) {
            Dimension.APPLICATION -> key.name.takeIf { key.uid != null && PACKAGE.matches(it) && app(it, key.uid) }.orEmpty()
            // The verified bundled catalogue resolver is the trust boundary;
            // arbitrary raw/registrable domains are NOT durable labels here.
            Dimension.WEBSITE -> site(key.name)?.takeIf(SERVICE::matches).orEmpty()
            Dimension.NODE -> key.name.takeIf { safeLeaf(it) && node(it) }.orEmpty()
        }
    }

    private fun safeLeaf(name: String): Boolean =
        name.length in 1..128 && name.trim() == name && name.any { it.isLetter() } &&
            name.toByteArray(Charsets.UTF_8).size <= 256 &&
            name.none { Character.isISOControl(it) || Character.getType(it) == Character.FORMAT.toInt() ||
                it in "/\\@?=#:%[]" || it == '\ufffd' }

    private fun localDay(millis: Long): Day = GregorianCalendar(zone, Locale.ROOT).apply { timeInMillis = millis }.let {
        Day(it.get(Calendar.ERA), it.get(Calendar.YEAR), it.get(Calendar.DAY_OF_YEAR))
    }
    // Both arguments are nonnegative bounded wall/monotonic differences.
    private fun distance(a: Long, b: Long): Long = if (a >= b) a - b else b - a

    companion object {
        private const val MAX_CLOCK_SKEW_MS = 2000L
        private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)+")
        private val SERVICE = Regex("service:[a-z0-9][a-z0-9_-]{0,63}")
    }
}
