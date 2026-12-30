package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.UUID

/**
 * Private app/service IPC only. A canonical bounded String avoids untrusted
 * Parcel collection lengths and preserves the existing KAIDL primitive path.
 * All DTOs are generated serializers, with exact wire version+strict readback.
 * Never export/log this string; labels are private reviewed history.
 */
@Serializable
internal data class TrafficHistoryEnvelope(
    val version: Int = 1,
    val status: String,
    val ledger: TrafficHistoryWireLedger? = null,
) { override fun toString() = "TrafficHistoryEnvelope(<redacted>)" }

@Serializable
internal data class TrafficHistoryWireLedger(
    val engine: String, val profileId: String, val dataEpoch: String, val revision: Long,
    val zoneId: String, val asOfMillis: Long, val asOfCivilDay: Int, val everRecorded: Boolean,
    val partial: Boolean, val periods: List<TrafficHistoryWirePeriod>,
) { override fun toString() = "TrafficHistoryWireLedger(<redacted>)" }

@Serializable
internal data class TrafficHistoryWirePeriod(
    val period: String, val firstDay: Int, val lastDay: Int, val upload: Long, val download: Long,
    // Exactly APPLICATION, WEBSITE, NODE ordered axes. Each row contains only
    // finished aggregate label/counters; no raw flow, UID, controller or lease.
    val axes: List<List<TrafficHistoryWireRank>>,
) { override fun toString() = "TrafficHistoryWirePeriod(<redacted>)" }

@Serializable
internal data class TrafficHistoryWireRank(
    val kind: String, val label: String, val upload: Long, val download: Long,
) { override fun toString() = "TrafficHistoryWireRank(<redacted>)" }

object TrafficHistoryWire {
    const val MAX_PARCEL_BYTES = 128 * 1024
    private const val MAX_CHARS = 60 * 1024
    private const val MAX_UTF8_BYTES = 128 * 1024
    private val json = Json { encodeDefaults = true; ignoreUnknownKeys = false }

    private fun id(s: String): UUID {
        require(s.length == 36)
        return UUID.fromString(s).also { require(it.toString() == s) }
    }
    private fun shape(text: String): Boolean =
        text.length in 1..MAX_CHARS && text.toByteArray(Charsets.UTF_8).size <= MAX_UTF8_BYTES &&
            text.toByteArray(Charsets.UTF_8).toString(Charsets.UTF_8) == text

    private fun encode(envelope: TrafficHistoryEnvelope): String {
        val text = json.encodeToString(TrafficHistoryEnvelope.serializer(), envelope)
        require(shape(text))
        return text
    }

    internal fun encodeRead(result: TrafficHistoryRead): String = try {
        when (result) {
            is TrafficHistoryRead.Available -> encode(TrafficHistoryEnvelope(status = "AVAILABLE", ledger = wire(result.ledger)))
            TrafficHistoryRead.Missing -> encode(TrafficHistoryEnvelope(status = "MISSING"))
            TrafficHistoryRead.Unavailable -> encode(TrafficHistoryEnvelope(status = "UNAVAILABLE"))
        }
    } catch (_: Exception) { unavailable() }

    internal fun encodeClear(result: TrafficHistoryClearResult): String = try {
        when (result) {
            is TrafficHistoryClearResult.Cleared -> encode(TrafficHistoryEnvelope(status = "CLEARED", ledger = wire(result.ledger)))
            TrafficHistoryClearResult.Stale -> encode(TrafficHistoryEnvelope(status = "STALE"))
            TrafficHistoryClearResult.Unavailable -> encode(TrafficHistoryEnvelope(status = "UNAVAILABLE"))
        }
    } catch (_: Exception) { unavailable() }

    internal fun unavailable() = encode(TrafficHistoryEnvelope(status = "UNAVAILABLE"))

    private fun decode(text: String): TrafficHistoryEnvelope {
        require(shape(text))
        // Bound parser depth and duplicate field handling before generated
        // deserializer; same existing validator used by persisted app policy.
        com.github.kr328.clash.service.route.LocalPolicyJsonKeys.requireUnique(text)
        val result = json.decodeFromString(TrafficHistoryEnvelope.serializer(), text)
        require(result.version == 1 && encode(result) == text)
        return result
    }

    fun decodeRead(raw: String, expected: TrafficHistoryScope): TrafficHistoryRead = try {
        val value = decode(raw)
        when (value.status) {
            "AVAILABLE" -> TrafficHistoryRead.Available(ledger(requireNotNull(value.ledger), expected))
            "MISSING" -> { require(value.ledger == null); TrafficHistoryRead.Missing }
            "UNAVAILABLE" -> { require(value.ledger == null); TrafficHistoryRead.Unavailable }
            else -> TrafficHistoryRead.Unavailable
        }
    } catch (_: Exception) { TrafficHistoryRead.Unavailable }

    fun decodeClear(raw: String, expected: TrafficHistoryScope, expectedEpoch: UUID,
                    expectedRevision: Long, expectedEverRecorded: Boolean? = null): TrafficHistoryClearResult = try {
        val value = decode(raw)
        when (value.status) {
            "CLEARED" -> {
                val l = ledger(requireNotNull(value.ledger), expected)
                require(expectedRevision > 0 && expectedRevision < Long.MAX_VALUE &&
                    l.revision == expectedRevision + 1 && l.dataEpoch != expectedEpoch &&
                    (expectedEverRecorded == null || l.everRecorded == expectedEverRecorded) &&
                    l.periods.values.all { it.upload == 0L && it.download == 0L && it.rows.values.all { rows -> rows.isEmpty() } })
                TrafficHistoryClearResult.Cleared(l)
            }
            "STALE" -> { require(value.ledger == null); TrafficHistoryClearResult.Stale }
            "UNAVAILABLE" -> { require(value.ledger == null); TrafficHistoryClearResult.Unavailable }
            else -> TrafficHistoryClearResult.Unavailable
        }
    } catch (_: Exception) { TrafficHistoryClearResult.Unavailable }

    private fun wire(l: TrafficHistoryLedgerView): TrafficHistoryWireLedger {
        val wire = TrafficHistoryWireLedger(l.scope.engine.name, l.scope.profileId.toString(),
            l.dataEpoch.toString(), l.revision, l.zoneId, l.asOfMillis, l.asOfCivilDay,
            l.everRecorded, l.partial, TrafficHistoryPeriod.values().map { p ->
                val v = l.periods.getValue(p)
                TrafficHistoryWirePeriod(p.name, v.firstDay, v.lastDay, v.upload, v.download,
                    TrafficHistoryDimension.values().map { d -> v.rows.getValue(d).map { r ->
                        TrafficHistoryWireRank(r.kind.name, r.label, r.upload, r.download)
                    } })
            })
        // Server validates the same strict client shape before yielding any data.
        ledger(wire, l.scope)
        return wire
    }

    private fun ledger(l: TrafficHistoryWireLedger, expected: TrafficHistoryScope): TrafficHistoryLedgerView {
        require(ConnectionEngine.valueOf(l.engine) == expected.engine && id(l.profileId) == expected.profileId)
        val epoch = id(l.dataEpoch)
        require(l.revision > 0L && l.partial && l.asOfMillis >= 0L)
        val ranges = TrafficHistoryStore.ranges(l.asOfMillis, l.zoneId)
        require(l.asOfCivilDay == ranges.getValue(TrafficHistoryPeriod.TODAY).first)
        val periods = TrafficHistoryPeriod.values()
        val dimensions = TrafficHistoryDimension.values()
        require(l.periods.size == periods.size)
        val converted = periods.associateWith { p ->
            val v = l.periods[p.ordinal]
            val range = ranges.getValue(p)
            require(v.period == p.name && v.firstDay == range.first && v.lastDay == range.second)
            TrafficHistoryStore.add(v.upload, v.download)
            require(l.everRecorded || (v.upload == 0L && v.download == 0L))
            require(v.axes.size == dimensions.size)
            val rows = dimensions.associateWith { d ->
                val axis = v.axes[d.ordinal]
                require(axis.size <= 20)
                var named = 0
                var phase = 0
                var up = 0L; var down = 0L
                var previousLabel: String? = null
                var previousBytes = Long.MAX_VALUE
                val labels = HashSet<String>()
                axis.map { r ->
                    val kind = TrafficHistoryRankKind.valueOf(r.kind)
                    val total = TrafficHistoryStore.add(r.upload, r.download)
                    require(total > 0L)
                    up = TrafficHistoryStore.add(up, r.upload)
                    down = TrafficHistoryStore.add(down, r.download)
                    when (kind) {
                        TrafficHistoryRankKind.NAMED -> {
                            require(phase == 0 && ++named <= 18 && r.label.isNotEmpty() &&
                                TrafficHistoryStore.durableLabelOk(expected.engine, d, r.label) && labels.add(r.label))
                            require(total < previousBytes || (total == previousBytes &&
                                (previousLabel == null || TrafficHistoryStore.utf8Compare(previousLabel!!, r.label) < 0)))
                            previousLabel = r.label; previousBytes = total
                        }
                        TrafficHistoryRankKind.UNKNOWN -> {
                            require(phase == 0 && r.label.isEmpty()); phase = 1
                        }
                        TrafficHistoryRankKind.OTHER -> {
                            require(phase <= 1 && r.label.isEmpty()); phase = 2
                        }
                    }
                    TrafficHistoryRank(r.label, r.upload, r.download, kind)
                }.also { require(up == v.upload && down == v.download) }
            }
            TrafficHistoryPeriodView(v.firstDay, v.lastDay, v.upload, v.download, rows)
        }
        return TrafficHistoryLedgerView(expected, epoch, l.revision, l.zoneId, l.asOfMillis,
            l.asOfCivilDay, l.everRecorded, converted)
    }
}
