package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import kotlinx.serialization.json.Json
import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class TrafficHistoryWireTest {
    private val profile = UUID(0, 1)
    private val scope = TrafficHistoryScope(ConnectionEngine.RUST, profile)
    private val now = 1_800_000_000_000L
    private val json = Json { encodeDefaults = true }
    private class Blobs : TrafficHistoryBlobs {
        var value: ByteArray? = null
        override fun read(scope: TrafficHistoryScope) = value?.copyOf()
        override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) { value = bytes.copyOf() }
    }
    private fun actual(): Pair<TrafficHistoryStore, TrafficHistoryLedgerView> {
        val store = TrafficHistoryStore(Blobs(), 0)
        val lease = store.activate(ConnectionScope(scope.engine, profile, UUID(0, 2), 1), "UTC", now)!!
        val entries = (0 until 40).flatMap {
            listOf(TrafficHistoryDelta(TrafficHistoryDimension.APPLICATION, "com.example.app$it", 9, 3),
                TrafficHistoryDelta(TrafficHistoryDimension.WEBSITE, "service:fixture$it", 9, 3),
                TrafficHistoryDelta(TrafficHistoryDimension.NODE, "Fixture $it", 9, 3))
        }
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(lease,
            TrafficHistoryBatch(lease.scope, lease.dataEpoch, 1L, now, 0L, "UTC", entries), now))
        val snapshot = (store.readAll(scope, now) as TrafficHistoryRead.Available).ledger
        return store to snapshot
    }
    private fun encode(l: TrafficHistoryLedgerView) = TrafficHistoryWire.encodeRead(TrafficHistoryRead.Available(l))
    @Test fun generatedSerializerRoundTripRealReadAllAndClear() {
        val (store, l) = actual(); val encoded = encode(l)
        assertTrue(encoded.length * 2 + 8 < TrafficHistoryWire.MAX_PARCEL_BYTES)
        val decoded = (TrafficHistoryWire.decodeRead(encoded, scope) as TrafficHistoryRead.Available).ledger
        assertEquals(l.revision, decoded.revision); assertEquals(l.dataEpoch, decoded.dataEpoch)
        assertEquals(l.asOfCivilDay, decoded.asOfCivilDay)
        for ((p, original) in l.periods) {
            val d = decoded.periods.getValue(p)
            assertEquals(original.upload, d.upload); assertEquals(original.download, d.download)
            for (rows in d.rows.values) {
                assertEquals(d.upload, rows.sumOf { it.upload }); assertEquals(d.download, rows.sumOf { it.download })
            }
        }
        val cleared = store.clear(scope, l.dataEpoch, l.revision, now)
        val wire = TrafficHistoryWire.encodeClear(cleared)
        val validated = TrafficHistoryWire.decodeClear(wire, scope, l.dataEpoch, l.revision, true)
            as TrafficHistoryClearResult.Cleared
        assertTrue(validated.ledger.everRecorded)
        assertTrue(validated.ledger.periods.values.all { it.upload == 0L && it.download == 0L })
        assertSame(TrafficHistoryClearResult.Unavailable,
            TrafficHistoryWire.decodeClear(wire, scope, l.dataEpoch, l.revision - 1))
        assertSame(TrafficHistoryClearResult.Unavailable,
            TrafficHistoryWire.decodeClear(wire, scope, validated.ledger.dataEpoch, l.revision))
    }
    @Test fun noncanonicalDuplicateUnknownScopeAndOversizeAreUnavailable() {
        val (_, l) = actual(); val encoded = encode(l)
        for (invalid in listOf(" $encoded", encoded.replace("\"version\":1", "\"version\":1,\"version\":1"),
            encoded.replace("\"version\":1", "\"version\":2"), encoded.replace("\"version\":1", "\"version\":1,\"unknown\":true"),
            "x".repeat(130_000))) {
            assertSame(TrafficHistoryRead.Unavailable, TrafficHistoryWire.decodeRead(invalid, scope))
        }
        assertSame(TrafficHistoryRead.Unavailable, TrafficHistoryWire.decodeRead(encoded, scope.copy(engine = ConnectionEngine.GO)))
        assertSame(TrafficHistoryRead.Unavailable, TrafficHistoryWire.decodeRead(encoded, scope.copy(profileId = UUID(0, 9))))
    }
    @Test fun mutatedPeriodConservationLabelsAndClearStatusAreRejected() {
        val (_, l) = actual()
        val e = json.decodeFromString(TrafficHistoryEnvelope.serializer(), encode(l))
        val w = e.ledger!!; val actualPeriod = w.periods[0]; val axes = actualPeriod.axes
        val axis = axes[0]
        val invalidPeriods = listOf(
            actualPeriod.copy(firstDay = 1),
            actualPeriod.copy(upload = actualPeriod.upload + 1),
            actualPeriod.copy(axes = axes.toMutableList().apply { this[0] = axis.reversed() }),
            actualPeriod.copy(axes = axes.toMutableList().apply {
                this[0] = axis.toMutableList().apply { this[0] = this[0].copy(label = "https://example.invalid/?t=fixture") }
            }),
            actualPeriod.copy(axes = axes.toMutableList().apply { this[0] = axis + axis[0] }),
        )
        for (p in invalidPeriods) {
            val bad = e.copy(ledger = w.copy(periods = w.periods.toMutableList().apply { this[0] = p }))
            assertSame(TrafficHistoryRead.Unavailable, TrafficHistoryWire.decodeRead(
                json.encodeToString(TrafficHistoryEnvelope.serializer(), bad), scope))
        }
        val nonzeroClear = e.copy(status = "CLEARED", ledger = w.copy(dataEpoch = UUID(0, 99).toString(), revision = w.revision + 1))
        assertSame(TrafficHistoryClearResult.Unavailable, TrafficHistoryWire.decodeClear(
            json.encodeToString(TrafficHistoryEnvelope.serializer(), nonzeroClear), scope, l.dataEpoch, l.revision, true))
    }
    @Test fun maximumAllThreePeriodsAndAxesStayFarBelowBinderLimit() {
        val store = TrafficHistoryStore(Blobs(), 0)
        val zone = java.util.TimeZone.getTimeZone("UTC")
        fun instant(month: Int) = java.util.GregorianCalendar(zone).apply {
            clear(); set(2026, month - 1, 1, 12, 0, 0)
        }.timeInMillis
        val prev = instant(11); val today = instant(12)
        val lease = store.activate(ConnectionScope(scope.engine, profile, UUID(0, 2), 1), "UTC", prev)!!
        val entries = (0 until 40).flatMap {
            listOf(TrafficHistoryDelta(TrafficHistoryDimension.APPLICATION, "com.example." + "a".repeat(110) + it, 9, 3),
                TrafficHistoryDelta(TrafficHistoryDimension.WEBSITE, "service:" + "a".repeat(75) + it, 9, 3),
                TrafficHistoryDelta(TrafficHistoryDimension.NODE, "地".repeat(80) + "$it", 9, 3))
        } + TrafficHistoryDimension.values().map { TrafficHistoryDelta(it, "", 1, 0) }
        for ((seq, date) in listOf(prev, today).withIndex()) {
            assertEquals(TrafficHistoryCommit.APPLIED, store.append(lease,
                TrafficHistoryBatch(lease.scope, lease.dataEpoch, seq + 1L, date, seq.toLong(), "UTC", entries), date))
        }
        val l = (store.readAll(scope, today) as TrafficHistoryRead.Available).ledger
        val raw = encode(l)
        assertTrue(raw.length * 2 + 16 < TrafficHistoryWire.MAX_PARCEL_BYTES)
        assertTrue(raw.toByteArray(Charsets.UTF_8).size < TrafficHistoryWire.MAX_PARCEL_BYTES)
        val restored = (TrafficHistoryWire.decodeRead(raw, scope) as TrafficHistoryRead.Available).ledger
        assertEquals(180, restored.periods.values.sumOf { it.rows.values.sumOf { ranks -> ranks.size } })
        assertTrue(restored.periods.values.all { it.upload == 361L && it.download == 120L })
    }

    @Test fun goWireNamedWebsiteRequiresKnownCatalogWhileRustMayCarryReviewedRoot() {
        val goScope = scope.copy(engine = ConnectionEngine.GO)
        val store = TrafficHistoryStore(Blobs(), 0)
        val lease = store.activate(ConnectionScope(goScope.engine, profile, UUID(0, 2), 1), "UTC", now)!!
        val entries = listOf(TrafficHistoryDelta(TrafficHistoryDimension.APPLICATION, "", 3, 1),
            TrafficHistoryDelta(TrafficHistoryDimension.WEBSITE, "service:openai", 3, 1),
            TrafficHistoryDelta(TrafficHistoryDimension.NODE, "", 3, 1))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(lease,
            TrafficHistoryBatch(lease.scope, lease.dataEpoch, 1L, now, 0L, "UTC", entries), now))
        val ledger = (store.readAll(goScope, now) as TrafficHistoryRead.Available).ledger
        val valid = encode(ledger)
        assertTrue(TrafficHistoryWire.decodeRead(valid, goScope) is TrafficHistoryRead.Available)
        for (name in listOf("openai.com", "service:unknown_fixture")) {
            val altered = valid.replace("service:openai", name)
            assertNotEquals(valid, altered)
            assertSame(TrafficHistoryRead.Unavailable, TrafficHistoryWire.decodeRead(altered, goScope))
        }
        val rustStore = TrafficHistoryStore(Blobs(), 0)
        val rustLease = rustStore.activate(ConnectionScope(scope.engine, profile, UUID(0, 2), 1), "UTC", now)!!
        val reviewed = entries.map {
            if (it.dimension == TrafficHistoryDimension.WEBSITE) TrafficHistoryDelta(it.dimension, "example.com", 3, 1) else it
        }
        assertEquals(TrafficHistoryCommit.APPLIED, rustStore.append(rustLease, TrafficHistoryBatch(
            rustLease.scope, rustLease.dataEpoch, 1, now, 0, "UTC", reviewed), now))
        val rust = (rustStore.readAll(scope, now) as TrafficHistoryRead.Available).ledger
        assertTrue(TrafficHistoryWire.decodeRead(encode(rust), scope) is TrafficHistoryRead.Available)
    }

}
