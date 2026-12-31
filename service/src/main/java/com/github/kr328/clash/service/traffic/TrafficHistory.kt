package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.service.model.PurposeDomainCatalog
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.security.MessageDigest
import java.util.Calendar
import java.util.Collections
import java.util.GregorianCalendar
import java.util.TimeZone
import java.util.UUID

/** Unwired candidate. Only the authorized service owner may hold a lease.
 * The observation is a partial lower bound, never provider quota or all traffic.
 * No native row ID, URL, IP, credential, connection time series or raw sample is stored.
 */
data class TrafficHistoryScope(val engine: ConnectionEngine, val profileId: UUID) {
    override fun toString() = "TrafficHistoryScope(<redacted>)"
}
enum class TrafficHistoryDimension { APPLICATION, WEBSITE, NODE }
enum class TrafficHistoryPeriod { TODAY, THIS_MONTH, LAST_MONTH }
internal class TrafficHistoryDelta(
    val dimension: TrafficHistoryDimension, val label: String, val upload: Long, val download: Long,
) {
    override fun toString() = "TrafficHistoryDelta(<redacted>)"
}
internal class TrafficHistoryBatch(
    val scope: ConnectionScope, val dataEpoch: UUID, val sequence: Long,
    val capturedAtMillis: Long, val elapsedNanos: Long, val zoneId: String,
    entries: List<TrafficHistoryDelta>,
    val priorCapturedAtMillis: Long? = null,
    priorEntries: List<TrafficHistoryDelta> = emptyList(),
) {
    val entries: List<TrafficHistoryDelta> =
        Collections.unmodifiableList(entries.take(TrafficHistoryStore.MAX_BATCH_ROWS + 1))
    val priorEntries: List<TrafficHistoryDelta> =
        Collections.unmodifiableList(priorEntries.take(TrafficHistoryStore.MAX_BATCH_ROWS + 1))
    override fun toString() = "TrafficHistoryBatch(<redacted>)"
}
internal class TrafficHistoryLease internal constructor(
    val scope: ConnectionScope, val dataEpoch: UUID, val nextSequence: Long, val zoneId: String,
) {
    override fun toString() = "TrafficHistoryLease(<redacted>)"
}
enum class TrafficHistoryRankKind { NAMED, UNKNOWN, OTHER }
class TrafficHistoryRank internal constructor(
    val label: String, val upload: Long, val download: Long, val kind: TrafficHistoryRankKind,
) {
    override fun toString() = "TrafficHistoryRank(<redacted>)"
}
class TrafficHistoryPeriodView internal constructor(
    val firstDay: Int, val lastDay: Int, val upload: Long, val download: Long,
    rows: Map<TrafficHistoryDimension, List<TrafficHistoryRank>>,
) {
    val rows: Map<TrafficHistoryDimension, List<TrafficHistoryRank>> =
        Collections.unmodifiableMap(rows.mapValues { Collections.unmodifiableList(it.value.toList()) })
    override fun toString() = "TrafficHistoryPeriodView(<redacted>)"
}
class TrafficHistoryLedgerView internal constructor(
    val scope: TrafficHistoryScope, val dataEpoch: UUID, val revision: Long,
    val zoneId: String, val asOfMillis: Long, val asOfCivilDay: Int, val everRecorded: Boolean,
    periods: Map<TrafficHistoryPeriod, TrafficHistoryPeriodView>,
) {
    val partial = true
    val periods: Map<TrafficHistoryPeriod, TrafficHistoryPeriodView> =
        Collections.unmodifiableMap(periods.toMap())
    override fun toString() = "TrafficHistoryLedgerView(<redacted>)"
}
internal enum class TrafficHistoryCommit { APPLIED, ALREADY_APPLIED, THROTTLED, REJECTED, UNAVAILABLE }
sealed class TrafficHistoryRead {
    class Available internal constructor(val ledger: TrafficHistoryLedgerView) : TrafficHistoryRead()
    object Missing : TrafficHistoryRead()
    object Unavailable : TrafficHistoryRead()
}
sealed class TrafficHistoryClearResult {
    class Cleared internal constructor(val ledger: TrafficHistoryLedgerView) : TrafficHistoryClearResult()
    object Stale : TrafficHistoryClearResult()
    object Unavailable : TrafficHistoryClearResult()
}
internal interface TrafficHistoryBlobs {
    /** An absent blob is distinct from a malformed or unreadable blob (throw). */
    @Throws(IOException::class)
    fun read(scope: TrafficHistoryScope): ByteArray?
    /** Atomically replace, preserving old value on failure or providing recoverable
     * readback on uncertain completion. Caller serializes all operations. */
    @Throws(IOException::class)
    fun replace(scope: TrafficHistoryScope, bytes: ByteArray)
    /** Explicit profile deletion only. Default keeps unsupported backends safe. */
    fun delete(scope: TrafficHistoryScope): Boolean = false
}

/** Single service-owned writer/read authority. Do not instantiate per activity,
 * per engine callback or process. No I/O or polling is scheduled by this class.
 */
internal class TrafficHistoryStore(
    private val blobs: TrafficHistoryBlobs,
    // Internal synthetic fixture can introduce a virtual no-delay cadence;
    // production authority uses the fixed default.
    private val minWriteIntervalMillis: Long = 30_000,
) {
    init { require(minWriteIntervalMillis in 0..60_000) }
    companion object {
        const val MAX_BATCH_ROWS = 3 * 4096
        const val MAX_BLOB_BYTES = 2 * 1024 * 1024
        private const val MAX_NAMES = 32
        private const val MAX_DAYS = 62
        private const val MAX_LABEL_BYTES = 256
        private const val MAGIC = 0x54524832 // TRH2, never a released schema
        private val dimensions = TrafficHistoryDimension.values()
        private val zones = TimeZone.getAvailableIDs().toHashSet()
        private val app = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")
        private val domainPart = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
        private val serviceId = Regex("service:[a-z0-9_-]{1,80}")
        private val numericHost = Regex("[0-9.]+")
        private fun checkedZone(id: String): TimeZone {
            require(id.length <= 128 && id in zones && (id == "UTC" || id.contains('/')))
            return TimeZone.getTimeZone(id)
        }
        private fun dateKey(c: Calendar): Int {
            require(c.get(Calendar.ERA) == GregorianCalendar.AD && c.get(Calendar.YEAR) in 1970..9999)
            return c.get(Calendar.YEAR) * 10000 + (c.get(Calendar.MONTH) + 1) * 100 + c.get(Calendar.DAY_OF_MONTH)
        }
        private fun dates(time: Long, zone: String): Pair<Int, Int> {
            require(time >= 0)
            val c = GregorianCalendar(checkedZone(zone)).apply { timeInMillis = time }
            val today = dateKey(c)
            c.set(Calendar.DAY_OF_MONTH, 1)
            c.add(Calendar.MONTH, -1)
            return today to dateKey(c)
        }
        internal fun ranges(time: Long, zone: String): Map<TrafficHistoryPeriod, Pair<Int, Int>> {
            val c = GregorianCalendar(checkedZone(zone)).apply { timeInMillis = time }
            val today = dateKey(c)
            c.set(Calendar.DAY_OF_MONTH, 1)
            val thisStart = dateKey(c)
            c.add(Calendar.DAY_OF_MONTH, -1)
            val prevEnd = dateKey(c)
            c.set(Calendar.DAY_OF_MONTH, 1)
            return linkedMapOf(TrafficHistoryPeriod.TODAY to (today to today),
                TrafficHistoryPeriod.THIS_MONTH to (thisStart to today),
                TrafficHistoryPeriod.LAST_MONTH to (dateKey(c) to prevEnd))
        }
        internal fun utf8Compare(a: String, b: String): Int {
            val x = a.toByteArray(Charsets.UTF_8); val y = b.toByteArray(Charsets.UTF_8)
            for (i in 0 until minOf(x.size, y.size)) {
                val difference = (x[i].toInt() and 255) - (y[i].toInt() and 255)
                if (difference != 0) return difference
            }
            return x.size - y.size
        }
        private fun validDate(day: Int): Boolean = try {
            val cal = GregorianCalendar(TimeZone.getTimeZone("UTC")).apply {
                isLenient = false
                clear()
                set(day / 10000, day / 100 % 100 - 1, day % 100)
            }
            cal.timeInMillis
            dateKey(cal) == day
        } catch (_: IllegalArgumentException) { false }
        internal fun labelOk(d: TrafficHistoryDimension, label: String): Boolean {
            if (label.isEmpty()) return true // explicit unknown
            if (label.length > 128 || label.toByteArray(Charsets.UTF_8).size > MAX_LABEL_BYTES ||
                label.trim() != label || label.toByteArray(Charsets.UTF_8).toString(Charsets.UTF_8) != label || label.any { it.isISOControl() ||
                    it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069' || it == '\ufffd' }) return false
            return when (d) {
                TrafficHistoryDimension.APPLICATION -> app.matches(label)
                TrafficHistoryDimension.WEBSITE -> serviceId.matches(label) ||
                    (label.contains('.') && label.substringAfterLast('.').any { it in 'a'..'z' } &&
                        !numericHost.matches(label) && label.split('.').all(domainPart::matches))
                // Caller separately proves this safe display label is a real leaf member.
                // No URLs/IPs/token delimiters are accepted by durable history.
                TrafficHistoryDimension.NODE -> !numericHost.matches(label) && label.none { it in ":/?@#=\\\\" }
            }
        }
        /** Go native observations are already aggregated by registrable root.
         * Named website rows can only be verified catalogue identities, never
         * raw domains or arbitrary service IDs. Keep Rust's reviewed PSL
         * contract unchanged. Empty label is Unknown; null is reserved Other. */
        internal fun durableLabelOk(engine: ConnectionEngine, d: TrafficHistoryDimension, label: String): Boolean =
            labelOk(d, label) && (engine != ConnectionEngine.GO || d != TrafficHistoryDimension.WEBSITE ||
                label.isEmpty() || PurposeDomainCatalog.isKnownServiceLabel(label))

        internal fun add(a: Long, b: Long): Long {
            require(a >= 0 && b >= 0 && a <= Long.MAX_VALUE - b)
            return a + b
        }
        private fun stamp(out: DataOutputStream, value: UUID) {
            out.writeLong(value.mostSignificantBits)
            out.writeLong(value.leastSignificantBits)
        }
        private fun stamp(input: DataInputStream) = UUID(input.readLong(), input.readLong())
        private fun writeText(out: DataOutputStream, value: String) {
            val b = value.toByteArray(Charsets.UTF_8)
            require(b.size <= MAX_LABEL_BYTES)
            out.writeInt(b.size)
            out.write(b)
        }
        private fun readText(input: DataInputStream): String {
            val count = input.readInt()
            require(count in 0..MAX_LABEL_BYTES)
            val bytes = ByteArray(count)
            input.readFully(bytes)
            val s = bytes.toString(Charsets.UTF_8)
            require(s.toByteArray(Charsets.UTF_8).contentEquals(bytes))
            return s
        }
    }

    private class Counts(var up: Long = 0, var down: Long = 0) {
        fun merge(u: Long, d: Long) { up = add(up, u); down = add(down, d) }
    }
    // null label is an explicit overflow bucket, "" is unknown.
    private class Day(val rows: Array<MutableMap<String?, Counts>> = Array(3) { LinkedHashMap() })
    private class Last(
        val owner: UUID, val generation: Long, val sequence: Long, val observedAt: Long,
        val elapsedNanos: Long, val digest: ByteArray,
    )
    private class State(
        val scope: TrafficHistoryScope, val epoch: UUID, val zone: String,
        var recorded: Boolean = false, var revision: Long = 0, var highWaterMillis: Long = 0,
        var last: Last? = null,
        val days: MutableMap<Int, Day> = sortedMapOf(),
    )
    private var lease: TrafficHistoryLease? = null
    private var provisional: State? = null
    private var captureLast: Last? = null
    private var captureHighWater: Long = 0
    private var activatedAtMillis: Long = 0
    private var uncertain: Pair<Long, ByteArray>? = null

    private fun scope(s: ConnectionScope) = TrafficHistoryScope(s.engine, s.profileId)
    private fun load(s: TrafficHistoryScope): State? = blobs.read(s)?.let {
        try { decode(s, it) } catch (_: Exception) { throw IOException("traffic-history-unavailable") }
    }
    private fun save(state: State) = blobs.replace(state.scope, encode(state))
    private fun prune(state: State, now: Long): Boolean {
        val (today, earliest) = dates(now, state.zone)
        // A local wall-clock regression must not erase future-relative entries.
        require(state.days.keys.none { it > today })
        return state.days.keys.removeAll { it < earliest }
    }
    @Synchronized
    fun activate(scope: ConnectionScope, zoneId: String, nowMillis: Long): TrafficHistoryLease? {
        // New foreground authority retires the previous one, even on a storage error.
        invalidateLease()
        return try {
            checkedZone(zoneId)
            val s = scope(scope)
            val state = load(s) ?: State(s, UUID.randomUUID(), zoneId).also { provisional = it }
            require(state.zone == zoneId)
            val (today, _) = dates(nowMillis, state.zone)
            require(state.days.keys.none { it > today } && state.highWaterMillis <= nowMillis)
            val previous = state.last?.takeIf { it.owner == scope.ownerEpoch && it.generation == scope.generation }
            captureLast = state.last
            captureHighWater = state.highWaterMillis
            activatedAtMillis = nowMillis
            TrafficHistoryLease(scope, state.epoch, add(previous?.sequence ?: 0, 1), state.zone)
                .also { lease = it }
        } catch (_: Exception) { null }
    }
    private fun invalidateLease() {
        lease = null; provisional = null; captureLast = null; captureHighWater = 0; activatedAtMillis = 0; uncertain = null
    }
    @Synchronized
    fun retire(authority: TrafficHistoryLease) {
        if (lease === authority) invalidateLease()
    }

    /** Cheap, foreground-only admission before a native sample. No timer/worker.
     * Caller keeps at most one in-flight capture and writes at most once every 30s;
     * pending durable retries use append's exact receipt path, not a new capture. */
    @Synchronized
    fun canObserve(authority: TrafficHistoryLease, nowMillis: Long, elapsedNanos: Long): Boolean =
        lease === authority && uncertain == null && nowMillis >= captureHighWater && elapsedNanos >= 0

    @Synchronized
    fun canCapture(authority: TrafficHistoryLease, nowMillis: Long, elapsedNanos: Long): Boolean = try {
        canObserve(authority, nowMillis, elapsedNanos) && cadenceReady(captureLast, authority.scope, nowMillis, elapsedNanos)
    } catch (_: Exception) { false }

    private fun cadenceReady(last: Last?, scope: ConnectionScope, at: Long, elapsed: Long): Boolean {
        if (last == null) return true
        if (at < last.observedAt || at - last.observedAt < minWriteIntervalMillis) return false
        if (last.owner == scope.ownerEpoch && last.generation == scope.generation &&
            (elapsed < last.elapsedNanos || elapsed - last.elapsedNanos < minWriteIntervalMillis * 1_000_000L))
            return false
        return true
    }

    @Synchronized
    fun append(authority: TrafficHistoryLease, batch: TrafficHistoryBatch, nowMillis: Long): TrafficHistoryCommit {
        if (lease !== authority || batch.scope != authority.scope || batch.dataEpoch != authority.dataEpoch ||
            batch.zoneId != authority.zoneId || batch.sequence <= 0 || batch.elapsedNanos < 0 ||
            batch.capturedAtMillis !in 0..nowMillis ||
            batch.entries.size > MAX_BATCH_ROWS || batch.priorEntries.size > MAX_BATCH_ROWS ||
            (batch.priorCapturedAtMillis == null) != batch.priorEntries.isEmpty() ||
            (batch.priorCapturedAtMillis != null && batch.scope.engine != ConnectionEngine.RUST)) return TrafficHistoryCommit.REJECTED
        return try {
            fun checkedRows(input: List<TrafficHistoryDelta>): List<TrafficHistoryDelta> {
                val rows = input.sortedWith { a, b ->
                    (a.dimension.ordinal - b.dimension.ordinal).takeIf { it != 0 } ?: utf8Compare(a.label, b.label)
                }
                val totals = Array(3) { Counts() }
                val seen = HashSet<Pair<TrafficHistoryDimension, String>>()
                for (r in rows) {
                    require(durableLabelOk(batch.scope.engine, r.dimension, r.label) && (r.upload > 0 || r.download > 0))
                    require(seen.add(r.dimension to r.label))
                    totals[r.dimension.ordinal].merge(r.upload, r.download)
                }
                require(totals.all { it.up == totals[0].up && it.down == totals[0].down })
                return rows
            }
            val rows = checkedRows(batch.entries)
            val priorRows = checkedRows(batch.priorEntries)
            val digest = batchDigest(batch, rows, priorRows)
            uncertain?.let { (sequence, expected) ->
                if (sequence != batch.sequence || !expected.contentEquals(digest)) return TrafficHistoryCommit.REJECTED
            }
            val s = scope(batch.scope)
            val state = load(s) ?: provisional?.takeIf { it.scope == s }?.let {
                State(it.scope, it.epoch, it.zone)
            } ?: return TrafficHistoryCommit.REJECTED
            require(state.epoch == batch.dataEpoch && state.zone == batch.zoneId)
            val previous = state.last?.takeIf { it.owner == batch.scope.ownerEpoch && it.generation == batch.scope.generation }
            if (previous?.sequence == batch.sequence) {
                return if (previous.digest.contentEquals(digest)) {
                    uncertain = null; captureLast = previous; captureHighWater = state.highWaterMillis; provisional = null
                    TrafficHistoryCommit.ALREADY_APPLIED
                } else TrafficHistoryCommit.REJECTED
            }
            require(nowMillis - batch.capturedAtMillis <= 30_000)
            require(batch.sequence == add(previous?.sequence ?: 0, 1))
            require(batch.capturedAtMillis >= state.highWaterMillis)
            require(previous == null || (batch.elapsedNanos > previous.elapsedNanos && batch.capturedAtMillis >= previous.observedAt))
            if (!cadenceReady(state.last, batch.scope, batch.capturedAtMillis, batch.elapsedNanos))
                return TrafficHistoryCommit.THROTTLED
            // Only Rust can carry previously observed totals across midnight.
            // The existing 30-second admission bound above applies to first write;
            // exact already-applied retries are checked before that bound.
            val (today, earliest) = dates(nowMillis, state.zone)
            val captureDay = dates(batch.capturedAtMillis, state.zone).first
            require(captureDay == today || (batch.scope.engine == ConnectionEngine.RUST &&
                batch.capturedAtMillis >= activatedAtMillis && captureDay in earliest..today))
            val priorDay = batch.priorCapturedAtMillis?.let { at ->
                require(at >= maxOf(state.highWaterMillis, activatedAtMillis) && at < batch.capturedAtMillis)
                dates(at, state.zone).first.also { require(it in earliest until captureDay) }
            }
            prune(state, nowMillis)
            fun mergeRows(dayKey: Int, dayRows: List<TrafficHistoryDelta>) {
                if (dayRows.isEmpty()) return
                val day = state.days.getOrPut(dayKey) { Day() }
                for (r in dayRows) {
                    val buckets = day.rows[r.dimension.ordinal]
                    val key = if (r.label.isEmpty() || buckets.containsKey(r.label) ||
                        buckets.keys.count { !it.isNullOrEmpty() } < MAX_NAMES) r.label else null
                    buckets.getOrPut(key) { Counts() }.merge(r.upload, r.download)
                }
                state.recorded = true
            }
            if (priorDay != null) mergeRows(priorDay, priorRows)
            mergeRows(captureDay, rows)
            if (rows.isNotEmpty() || priorRows.isNotEmpty()) {
                // Reject aggregate overflow before replacing any durable data.
                for (month in state.days.keys.map { it / 100 }.distinct()) sums(state, month)
            }
            state.revision = add(state.revision, 1)
            state.highWaterMillis = batch.capturedAtMillis
            state.last = Last(batch.scope.ownerEpoch, batch.scope.generation, batch.sequence,
                batch.capturedAtMillis, batch.elapsedNanos, digest)
            uncertain = batch.sequence to digest
            save(state)
            // Generic storage interface may return without persisting: settle
            // exact receipt in the durable state before advancing source marks.
            val confirmed = load(s)
            if (confirmed == null || confirmed.epoch != state.epoch || confirmed.revision != state.revision ||
                confirmed.last?.let { it.owner == batch.scope.ownerEpoch && it.generation == batch.scope.generation &&
                    it.sequence == batch.sequence && it.digest.contentEquals(digest) } != true)
                throw IOException("traffic-history-unavailable")
            provisional = null
            captureLast = confirmed.last
            captureHighWater = confirmed.highWaterMillis
            uncertain = null
            TrafficHistoryCommit.APPLIED
        } catch (_: IllegalArgumentException) { TrafficHistoryCommit.REJECTED }
        catch (_: Exception) {
            // I/O can be ambiguous. No new batch until exact same sequence/digest
            // is settled by durable readback; discard any mutable provisional state.
            provisional = provisional?.let { State(it.scope, it.epoch, it.zone) }
            TrafficHistoryCommit.UNAVAILABLE
        }
    }

    /** All requested periods come from one checked durable revision. Never prune on read. */
    @Synchronized
    fun readAll(s: TrafficHistoryScope, nowMillis: Long): TrafficHistoryRead = try {
        val state = load(s)
        if (state == null) TrafficHistoryRead.Missing
        else TrafficHistoryRead.Available(project(state, nowMillis))
    } catch (_: Exception) { TrafficHistoryRead.Unavailable }

    private fun project(state: State, nowMillis: Long): TrafficHistoryLedgerView {
        val (today, _) = dates(nowMillis, state.zone)
        require(state.days.keys.none { it > today } && state.highWaterMillis <= nowMillis)
        val periods = ranges(nowMillis, state.zone).mapValues { (_, range) ->
            val selected = state.days.filterKeys { it in range.first..range.second }
            val total = Array(3) { Counts() }
            val values = dimensions.associateWith { dim ->
                val result = LinkedHashMap<String?, Counts>()
                for (day in selected.values) for ((label, count) in day.rows[dim.ordinal]) {
                    result.getOrPut(label) { Counts() }.merge(count.up, count.down)
                    total[dim.ordinal].merge(count.up, count.down)
                }
                val sorted = result.entries.filter { !it.key.isNullOrEmpty() }.sortedWith { a, b ->
                    add(b.value.up, b.value.down).compareTo(add(a.value.up, a.value.down)).takeIf { it != 0 }
                        ?: utf8Compare(requireNotNull(a.key), requireNotNull(b.key))
                }
                val ranked = sorted.take(18).map { (label, counts) ->
                    TrafficHistoryRank(requireNotNull(label), counts.up, counts.down, TrafficHistoryRankKind.NAMED)
                }.toMutableList()
                result[""]?.let { ranked.add(TrafficHistoryRank("", it.up, it.down, TrafficHistoryRankKind.UNKNOWN)) }
                val other = Counts()
                result[null]?.let { other.merge(it.up, it.down) }
                for ((_, count) in sorted.drop(18)) other.merge(count.up, count.down)
                if (other.up > 0 || other.down > 0)
                    ranked.add(TrafficHistoryRank("", other.up, other.down, TrafficHistoryRankKind.OTHER))
                ranked
            }
            require(total.all { it.up == total[0].up && it.down == total[0].down })
            add(total[0].up, total[0].down)
            TrafficHistoryPeriodView(range.first, range.second, total[0].up, total[0].down, values)
        }
        return TrafficHistoryLedgerView(state.scope, state.epoch, state.revision, state.zone,
            nowMillis, today, state.recorded, periods)
    }

    /** Exact, scoped whole-ledger CAS, invoked only after user confirmation.
     * Return success only after durable readback of the new zero ledger. */
    @Synchronized
    fun clear(s: TrafficHistoryScope, expectedEpoch: UUID, expectedRevision: Long,
              nowMillis: Long): TrafficHistoryClearResult = try {
        val state = load(s)
        if (state == null || state.epoch != expectedEpoch || state.revision != expectedRevision)
            TrafficHistoryClearResult.Stale
        else {
            project(state, nowMillis) // Reject a regressed/ambiguous local clock.
            if (lease?.scope?.let(::scope) == s) invalidateLease()
            val next = State(s, UUID.randomUUID(), state.zone, recorded = state.recorded,
                revision = add(state.revision, 1), highWaterMillis = nowMillis)
            save(next)
            val confirmed = load(s)
            require(confirmed != null && confirmed.epoch == next.epoch && confirmed.revision == next.revision &&
                confirmed.recorded == state.recorded && confirmed.highWaterMillis == nowMillis && confirmed.days.isEmpty() && confirmed.last == null &&
                confirmed.zone == state.zone)
            val ledger = project(confirmed, nowMillis)
            require(ledger.periods.values.all { p -> p.upload == 0L && p.download == 0L && p.rows.values.all { it.isEmpty() } })
            TrafficHistoryClearResult.Cleared(ledger)
        }
    } catch (_: Exception) { TrafficHistoryClearResult.Unavailable }

    @Synchronized
    fun deleteProfile(profileId: UUID): Boolean {
        if (lease?.scope?.profileId == profileId) invalidateLease()
        // Both engine stores for this exact removed profile only. Evaluate both
        // even if the first cleanup fails.
        var cleaned = true
        for (engine in ConnectionEngine.values()) {
            try {
                if (!blobs.delete(TrafficHistoryScope(engine, profileId))) cleaned = false
            } catch (_: Exception) { cleaned = false }
        }
        return cleaned
    }

    private fun batchDigest(batch: TrafficHistoryBatch, rows: List<TrafficHistoryDelta>,
                            priorRows: List<TrafficHistoryDelta>): ByteArray {
        val raw = ByteArrayOutputStream()
        DataOutputStream(raw).use { out ->
            out.writeLong(batch.sequence); out.writeLong(batch.capturedAtMillis); out.writeLong(batch.elapsedNanos)
            fun writeRows(values: List<TrafficHistoryDelta>) {
                out.writeInt(values.size)
                for (r in values) {
                    out.writeByte(r.dimension.ordinal); writeText(out, r.label)
                    out.writeLong(r.upload); out.writeLong(r.download)
                }
            }
            writeRows(rows)
            // Keep the single-day/Go digest bytes exactly as before. The
            // optional trailing block is unambiguous after length-framed rows.
            batch.priorCapturedAtMillis?.let { at ->
                out.writeLong(at)
                writeRows(priorRows)
            }
        }
        return MessageDigest.getInstance("SHA-256").digest(raw.toByteArray())
    }
    private fun sums(state: State, month: Int) {
        val total = Array(3) { Counts() }
        for ((date, day) in state.days) if (date / 100 == month) {
            for (i in dimensions.indices) for (count in day.rows[i].values) total[i].merge(count.up, count.down)
        }
        require(total.all { it.up == total[0].up && it.down == total[0].down })
        add(total[0].up, total[0].down)
    }
    private fun encode(state: State): ByteArray {
        val raw = ByteArrayOutputStream()
        DataOutputStream(raw).use { o ->
            o.writeInt(MAGIC); o.writeByte(state.scope.engine.ordinal); stamp(o, state.scope.profileId)
            stamp(o, state.epoch); writeText(o, state.zone); o.writeBoolean(state.recorded); o.writeLong(state.revision); o.writeLong(state.highWaterMillis)
            o.writeBoolean(state.last != null)
            state.last?.let { last ->
                stamp(o, last.owner); o.writeLong(last.generation); o.writeLong(last.sequence)
                o.writeLong(last.observedAt); o.writeLong(last.elapsedNanos); o.write(last.digest)
            }
            require(state.days.size <= MAX_DAYS)
            o.writeInt(state.days.size)
            for ((date, day) in state.days) {
                o.writeInt(date)
                for (rows in day.rows) {
                    o.writeInt(rows.size)
                    for ((label, counts) in rows) {
                        o.writeBoolean(label != null); if (label != null) writeText(o, label)
                        o.writeLong(counts.up); o.writeLong(counts.down)
                    }
                }
            }
        }
        val body = raw.toByteArray()
        val checksum = MessageDigest.getInstance("SHA-256").digest(body)
        return (body + checksum).also { require(it.size <= MAX_BLOB_BYTES) }
    }
    private fun decode(scope: TrafficHistoryScope, bytes: ByteArray): State {
        require(bytes.size in 33..MAX_BLOB_BYTES)
        val body = bytes.copyOf(bytes.size - 32)
        require(MessageDigest.isEqual(MessageDigest.getInstance("SHA-256").digest(body),
            bytes.copyOfRange(body.size, bytes.size)))
        return DataInputStream(ByteArrayInputStream(body)).use { i ->
            require(i.readInt() == MAGIC && i.readUnsignedByte() == scope.engine.ordinal && stamp(i) == scope.profileId)
            val state = State(scope, stamp(i), readText(i), i.readBoolean(), i.readLong(), i.readLong())
            require(state.revision > 0 && state.highWaterMillis >= 0)
            checkedZone(state.zone)
            if (i.readBoolean()) {
                state.last = Last(stamp(i), i.readLong(), i.readLong(), i.readLong(), i.readLong(), ByteArray(32).also(i::readFully))
                state.last!!.let { require(it.generation > 0 && it.sequence > 0 && it.observedAt == state.highWaterMillis && it.elapsedNanos >= 0) }
            }
            val count = i.readInt()
            require(count in 0..MAX_DAYS && (state.recorded || count == 0))
            repeat(count) {
                val date = i.readInt()
                require(validDate(date) && date !in state.days)
                val day = Day()
                for (dim in dimensions) {
                    val size = i.readInt()
                    require(size in 1..MAX_NAMES + 2)
                    val rows = day.rows[dim.ordinal]
                    repeat(size) {
                        val label = if (i.readBoolean()) readText(i) else null
                        require(label == null || durableLabelOk(scope.engine, dim, label))
                        val up = i.readLong(); val down = i.readLong()
                        require(up >= 0 && down >= 0 && (up > 0 || down > 0) && label !in rows)
                        rows[label] = Counts(up, down)
                    }
                    require(rows.keys.count { !it.isNullOrEmpty() } <= MAX_NAMES)
                }
                state.days[date] = day
            }
            require(i.read() == -1)
            state.days.keys.map { it / 100 }.distinct().forEach { sums(state, it) }
            state
        }
    }
}
