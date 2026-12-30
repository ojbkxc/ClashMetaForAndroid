// Synthetic fixture producer: compile with the actual service store and shared
// ConnectionScope source in a standalone JVM module. No Android/device/real data.
// Epoch names E1/E2/E3 are deterministic fixture aliases for independently
// minted UUIDs, whose equality/change is checked by the producer itself.
package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.service.model.PurposeDomainCatalog
import java.util.GregorianCalendar
import java.util.TimeZone
import java.util.UUID

private class MemoryFixture : TrafficHistoryBlobs {
    private val bytes = HashMap<TrafficHistoryScope, ByteArray>()
    override fun read(scope: TrafficHistoryScope) = bytes[scope]?.copyOf()
    override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) { this.bytes[scope] = bytes.copyOf() }
}

private val zone = "Asia/Shanghai"
private val dimensions = TrafficHistoryDimension.values()

private fun time(month: Int, day: Int): Long =
    GregorianCalendar(TimeZone.getTimeZone(zone)).apply {
        clear(); set(2028, month - 1, day, 12, 0, 0)
    }.timeInMillis

private fun named(i: Int, up: Long, down: Long, node: String? = null): List<TrafficHistoryDelta> {
    val name = i.toString().padStart(2, '0')
    return listOf(
        TrafficHistoryDelta(dimensions[0], "com.example.fixture$name", up, down),
        TrafficHistoryDelta(dimensions[1], "fixture$name.invalid", up, down),
        TrafficHistoryDelta(dimensions[2], node ?: "Fixture $name", up, down),
    )
}
private fun unknown(up: Long, down: Long) =
    dimensions.map { TrafficHistoryDelta(it, "", up, down) }

private fun emit(tag: String, epochAlias: String, ledger: TrafficHistoryLedgerView) {
    fun line(vararg fields: Any) = println(fields.joinToString("\t"))
    line("LEDGER", tag, ledger.scope.engine, ledger.scope.profileId, epochAlias,
        ledger.revision, ledger.zoneId, ledger.asOfMillis, ledger.asOfCivilDay,
        ledger.everRecorded, ledger.partial)
    for (period in TrafficHistoryPeriod.values()) {
        val p = ledger.periods.getValue(period)
        line("PERIOD", period, p.firstDay, p.lastDay, p.upload, p.download)
        for (dimension in dimensions)
            for (r in p.rows.getValue(dimension))
                line("ROW", dimension, r.kind, r.label, r.upload, r.download)
    }
    line("END")
}

fun main() {
    val storage = MemoryFixture()
    val store = TrafficHistoryStore(storage, minWriteIntervalMillis = 0)
    val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 1), UUID(0, 2), 1)
    val key = TrafficHistoryScope(scope.engine, scope.profileId)
    check(store.readAll(key, time(2, 29)) === TrafficHistoryRead.Missing)
    val lease = store.activate(scope, zone, time(2,29))!!
    fun append(seq: Long, at: Long, rows: List<TrafficHistoryDelta>) {
        val batch = TrafficHistoryBatch(scope, lease.dataEpoch, seq, at, seq, zone, rows)
        check(store.append(lease, batch, at) == TrafficHistoryCommit.APPLIED)
    }
    append(1, time(2, 29), named(0, 11, 12))
    append(2, time(3, 1), named(0, 7, 8) +
        named(40, 2, 1, "\uE000") + named(41, 2, 1, "\uD800\uDC00"))
    append(3, time(3, 2), (0..34).flatMap { named(it, 1, 2) } + unknown(5,6))
    val read = (store.readAll(key, time(3,2)) as TrafficHistoryRead.Available).ledger
    check(read.dataEpoch == lease.dataEpoch && read.partial && read.everRecorded)
    check(read.scope == key && read.zoneId == zone)
    check(store.readAll(TrafficHistoryScope(ConnectionEngine.GO, key.profileId), time(3,2)) === TrafficHistoryRead.Missing)
    emit("before", "E1", read)
    check(store.clear(key, read.dataEpoch, read.revision - 1, time(3,2)) === TrafficHistoryClearResult.Stale)
    val cleared = (store.clear(key, read.dataEpoch, read.revision, time(3,2))
        as TrafficHistoryClearResult.Cleared).ledger
    check(cleared.dataEpoch != read.dataEpoch && cleared.revision == read.revision + 1)
    check(cleared.everRecorded && cleared.scope == read.scope && cleared.zoneId == read.zoneId)
    check(cleared.periods.values.all { it.upload == 0L && it.download == 0L &&
        it.rows.values.all { rows -> rows.isEmpty() } })
    check(store.append(lease, TrafficHistoryBatch(scope, lease.dataEpoch, 4,
        time(3,2), 4, zone, unknown(1,1)), time(3,2)) == TrafficHistoryCommit.REJECTED)
    check(store.clear(key, read.dataEpoch, read.revision, time(3,2)) === TrafficHistoryClearResult.Stale)
    emit("cleared", "E2", cleared)

    // Same profile UUID in a separate engine and stored zone: no cross-engine
    // leak and actual local calendar membership through spring DST.
    val dstZone = "America/New_York"
    fun dstTime(day: Int, hour: Int, minute: Int) =
        GregorianCalendar(TimeZone.getTimeZone(dstZone)).apply {
            clear(); set(2028, 2, day, hour, minute, 0)
        }.timeInMillis
    val previous = dstTime(11, 23, 55)
    val beforeDst = dstTime(12, 1, 59)
    val afterDst = dstTime(12, 3, 1)
    check(afterDst - beforeDst == 120_000L)
    val goScope = scope.copy(engine = ConnectionEngine.GO, ownerEpoch = UUID(0,4))
    val goKey = TrafficHistoryScope(goScope.engine, goScope.profileId)
    val goLease = store.activate(goScope, dstZone, previous)!!
    // Go observes a catalog-covered registrable root; its durable website
    // identity must be the exact existing verified catalogue service ID, not
    // a synthetic raw root. The following unmatched observation is unknown.
    val knownService = requireNotNull(PurposeDomainCatalog.serviceIdForAggregatedRoot("openai.com"))
    check(knownService == "service:openai")
    fun goRows(up: Long, down: Long, website: String) = named(0,up,down).map {
        if (it.dimension == TrafficHistoryDimension.WEBSITE)
            TrafficHistoryDelta(it.dimension,website,it.upload,it.download) else it
    }
    for ((index, sample) in listOf(
        previous to goRows(3,4,knownService),
        beforeDst to goRows(5,6,knownService),
        afterDst to goRows(7,8,""),
    ).withIndex()) {
        val seq = index.toLong() + 1
        val batch = TrafficHistoryBatch(goScope, goLease.dataEpoch, seq,
            sample.first, seq, dstZone, sample.second)
        check(store.append(goLease, batch, sample.first) == TrafficHistoryCommit.APPLIED)
    }
    val dst = (store.readAll(goKey, afterDst) as TrafficHistoryRead.Available).ledger
    check(dst.scope == goKey && dst.zoneId == dstZone && dst.asOfCivilDay == 20280312)
    check(dst.dataEpoch != read.dataEpoch && dst.dataEpoch != cleared.dataEpoch)
    // Neither a raw host-like label nor an unknown syntactically valid
    // service ID can ever produce new Go durable website bytes.
    val beforeRejectedBytes = requireNotNull(storage.read(goKey))
    for (invalid in listOf("fixture00.invalid", "service:fixture-invalid")) {
        val rejected = TrafficHistoryBatch(goScope, goLease.dataEpoch, 4,
            afterDst, 4, dstZone, goRows(13,17,invalid))
        check(store.append(goLease, rejected, afterDst) == TrafficHistoryCommit.REJECTED)
        check(requireNotNull(storage.read(goKey)).contentEquals(beforeRejectedBytes))
    }
    val goAfterRejection = (store.readAll(goKey,afterDst) as TrafficHistoryRead.Available).ledger
    check(goAfterRejection.revision == dst.revision && goAfterRejection.dataEpoch == dst.dataEpoch)
    check(goAfterRejection.periods.values.map { it.upload to it.download } ==
        dst.periods.values.map { it.upload to it.download })
    check(dst.periods.getValue(TrafficHistoryPeriod.TODAY)
        .rows.getValue(TrafficHistoryDimension.WEBSITE).map { it.kind to it.label } ==
        listOf(TrafficHistoryRankKind.NAMED to knownService, TrafficHistoryRankKind.UNKNOWN to ""))
    val unchanged = (store.readAll(key, afterDst) as TrafficHistoryRead.Available).ledger
    check(unchanged.dataEpoch == cleared.dataEpoch && unchanged.revision == cleared.revision)
    check(unchanged.periods.values.all { it.upload == 0L && it.download == 0L })
    emit("dst", "E3", dst)
}
