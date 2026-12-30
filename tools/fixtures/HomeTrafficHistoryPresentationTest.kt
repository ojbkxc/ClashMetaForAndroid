package com.github.kr328.clash.design.model

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.service.traffic.*
import java.time.Instant
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test

/**
 * Host-only integration fixture. Compile the exact service authority source and
 * presentation model together; production app callers cannot forge internal
 * ledger constructors. No stored profiles, native core, network, Android view
 * runtime or user data.
 */
class HomeTrafficHistoryPresentationTest {
    private class Memory : TrafficHistoryBlobs {
        private val data = HashMap<TrafficHistoryScope, ByteArray>()
        override fun read(scope: TrafficHistoryScope) = data[scope]?.copyOf()
        override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) { data[scope] = bytes.copyOf() }
    }
    private val profile = UUID(1, 1)
    private val owner = UUID(1, 2)
    private val runtime = ConnectionScope(ConnectionEngine.RUST, profile, owner, 1)
    private val scope = TrafficHistoryScope(runtime.engine, runtime.profileId)
    private val utc = "UTC"
    private val dec = Instant.parse("2026-12-31T13:00:00Z").toEpochMilli()
    private val jan = Instant.parse("2027-01-02T13:00:00Z").toEpochMilli()
    private val nextDay = Instant.parse("2027-01-03T13:00:00Z").toEpochMilli()
    private fun store() = TrafficHistoryStore(Memory(), minWriteIntervalMillis = 0)
    private fun rows(up: Long, dn: Long = 0L) = TrafficHistoryDimension.entries.map {
        TrafficHistoryDelta(it, when (it) {
            TrafficHistoryDimension.APPLICATION -> "com.fixture.app"
            TrafficHistoryDimension.WEBSITE -> "fixture.invalid"
            TrafficHistoryDimension.NODE -> "Japan fixture"
        }, up, dn)
    }

    private fun append(store: TrafficHistoryStore, at: Long, up: Long, down: Long = 0L) {
        val lease = requireNotNull(store.activate(runtime, utc, at))
        val batch = TrafficHistoryBatch(runtime, lease.dataEpoch, lease.nextSequence, at, at * 1000L, utc,
            if (up > 0L || down > 0L) rows(up, down) else emptyList())
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(lease, batch, at))
    }

    private fun available(store: TrafficHistoryStore, at: Long) =
        (store.readAll(scope, at) as TrafficHistoryRead.Available).ledger

    private fun read(model: HomeTrafficHistoryPresentation, s: TrafficHistoryStore, at: Long): Boolean =
        model.finishRead(requireNotNull(model.beginRead()), s.readAll(scope, at))

    private fun newModel() = HomeTrafficHistoryPresentation().apply { confirmScope(scope) }

    @Test fun genuineMissingAndBaselineNeverShowUntilFirstPositivePersistentReceipt() {
        val store = store()
        val model = newModel()
        val ticket = requireNotNull(model.beginRead())
        assertNull(model.beginRead())
        assertTrue(model.finishRead(ticket, store.readAll(scope, jan)))
        assertFalse(model.view(jan, true).visible)
        append(store, jan, 0)
        assertTrue(read(model, store, jan))
        assertFalse(model.view(jan, true).visible)
        assertNull(model.requestClearConfirmation(jan))

        val at = jan + 1000
        append(store, at, 13, 5)
        assertTrue(read(model, store, at))
        val view = model.view(at, true)
        assertTrue(view.visible)
        assertEquals(HomeTrafficHistoryPresentation.Status.AVAILABLE, view.status)
        assertEquals(13L, view.data!!.upload)
        assertEquals(5L, view.data.download)
        assertTrue(view.canClear)
        assertTrue(view.canOpenActiveConnections)
        assertFalse(model.view(at, false).canOpenActiveConnections)
    }

    @Test fun allThreeRealPeriodsSwitchLocallyAndEmptyPeriodRetainsRecordedMarker() {
        val store = store()
        append(store, dec, 7)
        append(store, jan, 4)
        val model = newModel()
        assertTrue(read(model, store, jan))
        assertEquals(listOf(TrafficHistoryPeriod.TODAY, TrafficHistoryPeriod.THIS_MONTH,
            TrafficHistoryPeriod.LAST_MONTH), HomeTrafficHistoryPresentation.periodOrder)
        assertEquals(4L, model.view(jan, false).data!!.upload)
        model.selectPeriod(TrafficHistoryPeriod.THIS_MONTH)
        assertEquals(4L, model.view(jan, false).data!!.upload)
        model.selectPeriod(TrafficHistoryPeriod.LAST_MONTH)
        val last = model.view(jan, false)
        assertEquals(7L, last.data!!.upload)
        assertEquals(20261201, last.data.firstDay)
        assertEquals(20261231, last.data.lastDay)
        assertFalse(last.canOpenActiveConnections)
        for (r in last.data.rows.values) assertEquals(7L, r.sumOf { it.upload })

        assertEquals(HomeTrafficHistoryPresentation.Status.UNAVAILABLE, model.view(nextDay, false).status)
        assertNull(model.view(nextDay, false).data) // no yesterday/today mislabel
        assertTrue(read(model, store, nextDay))
        model.selectPeriod(TrafficHistoryPeriod.TODAY)
        assertTrue(model.view(nextDay, false).visible)
        assertEquals(0L, model.view(nextDay, false).data!!.upload)
        assertTrue(model.view(nextDay, false).data!!.rows.values.all { it.isEmpty() })
    }

    @Test fun transientUnreadabilityRetainsOnlyVerifiedSameDayPastRowsButDisablesClear() {
        val store = store(); append(store, jan, 10)
        val model = newModel(); assertTrue(read(model, store, jan))
        repeat(3) {
            assertFalse(model.finishRead(requireNotNull(model.beginRead()), TrafficHistoryRead.Unavailable))
            val view = model.view(jan, false)
            assertEquals(HomeTrafficHistoryPresentation.Status.PREVIOUS, view.status)
            assertEquals(10L, view.data!!.upload)
            assertFalse(view.canClear)
            assertFalse(view.canOpenActiveConnections)
            assertNull(model.requestClearConfirmation(jan))
        }
        // Unexpected durable absence is not a successful clear. Preserve shell,
        // don't disclose the old cached records until revalidated.
        assertFalse(model.finishRead(requireNotNull(model.beginRead()), TrafficHistoryRead.Missing))
        assertEquals(HomeTrafficHistoryPresentation.Status.UNAVAILABLE, model.view(jan, false).status)
        assertNull(model.view(jan, false).data)
        assertTrue(read(model, store, jan))
        assertEquals(10L, model.view(jan, false).data!!.upload)
    }

    @Test fun lifecycleAndEngineSwitchFenceReadbackAndKeepSameScopePastObservation() {
        val store = store(); append(store, jan, 11)
        val model = newModel(); assertTrue(read(model, store, jan))
        val old = requireNotNull(model.beginRead())
        model.invalidateScopeConfirmation()
        assertFalse(model.view(jan, true).visible)
        assertFalse(model.finishRead(old, store.readAll(scope, jan)))
        model.confirmScope(scope)
        assertEquals(HomeTrafficHistoryPresentation.Status.PREVIOUS, model.view(jan, false).status)
        val recheck = requireNotNull(model.beginRead())
        model.pause()
        assertFalse(model.finishRead(recheck, store.readAll(scope, jan)))
        assertEquals(11L, model.view(jan, false).data!!.upload)

        model.confirmScope(TrafficHistoryScope(ConnectionEngine.GO, profile))
        assertFalse(model.view(jan, true).visible)
        assertFalse(model.finishRead(requireNotNull(model.beginRead()), store.readAll(scope, jan)))
        assertFalse(model.view(jan, false).visible)
        model.confirmScope(TrafficHistoryScope(ConnectionEngine.RUST, UUID(3, 4)))
        assertFalse(model.view(jan, false).visible)
    }

    @Test fun explicitConfirmationCallsRealStoreCasAndClearedHistoryShellRemains() {
        val store = store(); append(store, jan, 42)
        val model = newModel(); assertTrue(read(model, store, jan))
        val oldLedger = available(store, jan)
        val first = requireNotNull(model.requestClearConfirmation(jan))
        assertNull(model.requestClearConfirmation(jan))
        assertNull(model.beginRead()) // do not queue a stale read behind the user decision
        model.cancelClearConfirmation(first)
        assertNull(model.confirmClear(first, jan))
        assertEquals(42L, model.view(jan, false).data!!.upload)
        model.selectPeriod(TrafficHistoryPeriod.LAST_MONTH)
        val prompt = requireNotNull(model.requestClearConfirmation(jan))
        assertEquals(oldLedger.dataEpoch, prompt.expectedEpoch)
        assertEquals(oldLedger.revision, prompt.expectedRevision)
        val command = requireNotNull(model.confirmClear(prompt, jan))
        assertNull(model.confirmClear(prompt, jan))
        assertEquals(HomeTrafficHistoryPresentation.Status.CLEARING, model.view(jan, true).status)
        assertNull(model.view(jan, false).data)
        assertNull(model.beginRead())
        val cleared = store.clear(command.scope, command.expectedEpoch, command.expectedRevision, jan)
        assertTrue(model.finishClear(command, cleared))
        assertFalse(model.finishClear(command, cleared))
        for (period in HomeTrafficHistoryPresentation.periodOrder) {
            model.selectPeriod(period)
            val view = model.view(jan, false)
            assertTrue(view.visible)
            assertEquals(0L, view.data!!.upload)
            assertEquals(0L, view.data.download)
            assertTrue(view.data.rows.values.all { it.isEmpty() })
        }

        // A queued old-epoch reply must not repopulate the cleared rows.
        assertFalse(model.finishRead(requireNotNull(model.beginRead()), TrafficHistoryRead.Available(oldLedger)))
        assertEquals(0L, model.view(jan, false).data!!.upload)
        assertTrue(read(model, store, jan))
        assertEquals(0L, model.view(jan, false).data!!.upload)
    }

    @Test fun ambiguousClearDoesNotShowOldRecordsOrRetryUntilIndependentDurableRead() {
        val store = store(); append(store, jan, 50)
        val model = newModel(); assertTrue(read(model, store, jan))
        val command = requireNotNull(model.confirmClear(requireNotNull(model.requestClearConfirmation(jan)), jan))
        val actual = store.clear(command.scope, command.expectedEpoch, command.expectedRevision, jan)
        assertTrue(actual is TrafficHistoryClearResult.Cleared)
        // Model receives no proof (e.g. Binder process detached after atomic commit).
        assertFalse(model.finishClear(command, TrafficHistoryClearResult.Unavailable))
        assertEquals(HomeTrafficHistoryPresentation.Status.UNAVAILABLE, model.view(jan, false).status)
        assertNull(model.view(jan, false).data)
        assertNull(model.requestClearConfirmation(jan))
        assertFalse(model.finishClear(command, actual))
        assertTrue(read(model, store, jan))
        assertTrue(model.view(jan, false).visible)
        assertEquals(0L, model.view(jan, false).data!!.upload)
    }

    @Test fun revisionRaceFailsClearAndMakesUserReconfirmAfterActualRead() {
        val store = store(); append(store, jan, 2)
        val model = newModel(); assertTrue(read(model, store, jan))
        val command = requireNotNull(model.confirmClear(requireNotNull(model.requestClearConfirmation(jan)), jan))
        val later = jan + 40_000
        append(store, later, 3)
        assertFalse(model.finishClear(command, store.clear(command.scope, command.expectedEpoch,
            command.expectedRevision, later)))
        assertNull(model.view(later, false).data)
        assertNull(model.requestClearConfirmation(later))
        assertTrue(read(model, store, later))
        assertEquals(5L, model.view(later, false).data!!.upload)
        assertTrue(requireNotNull(model.requestClearConfirmation(later)).expectedRevision > command.expectedRevision)
    }

    @Test fun actualTop18UnknownAndOtherStayDistinctWithConservedAuthorityTotals() {
        val store = store()
        val lease = requireNotNull(store.activate(runtime, utc, jan))
        val entries = TrafficHistoryDimension.entries.flatMap { dimension ->
            (1..24).map { i ->
                val name = when (dimension) {
                    TrafficHistoryDimension.APPLICATION -> "com.fixture.app$i"
                    TrafficHistoryDimension.WEBSITE -> "fixture$i.invalid"
                    TrafficHistoryDimension.NODE -> "Japan $i"
                }
                TrafficHistoryDelta(dimension, name, i.toLong(), 1)
            } + TrafficHistoryDelta(dimension, "", 9, 2)
        }
        val batch = TrafficHistoryBatch(runtime, lease.dataEpoch, lease.nextSequence, jan, 1, utc, entries)
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(lease, batch, jan))
        val model = newModel(); assertTrue(read(model, store, jan))
        val day = model.view(jan, false).data!!
        assertEquals(309L, day.upload)
        assertEquals(26L, day.download)
        for (r in day.rows.values) {
            assertEquals(18, r.count { it.kind == TrafficHistoryRankKind.NAMED })
            assertEquals(1, r.count { it.kind == TrafficHistoryRankKind.UNKNOWN })
            assertEquals(1, r.count { it.kind == TrafficHistoryRankKind.OTHER })
            assertEquals(309L, r.sumOf { it.upload })
            assertEquals(26L, r.sumOf { it.download })
            assertEquals(9L, r.single { it.kind == TrafficHistoryRankKind.UNKNOWN }.upload)
            assertEquals(21L, r.single { it.kind == TrafficHistoryRankKind.OTHER }.upload)
        }
    }

    @Test fun pinnedTimezoneControlsCivilDayWithoutReplacingYesterdayRelativeLabels() {
        val store = store()
        val zone = "Asia/Shanghai"
        val at = Instant.parse("2027-01-02T16:00:00Z").toEpochMilli()
        val lease = requireNotNull(store.activate(runtime, zone, at))
        val batch = TrafficHistoryBatch(runtime, lease.dataEpoch, lease.nextSequence, at, 1, zone, rows(3))
        assertEquals(TrafficHistoryCommit.APPLIED, store.append(lease, batch, at))
        val model = newModel()
        assertTrue(read(model, store, at))
        assertEquals(20270103, model.view(at, false).asOfCivilDay)
        assertEquals(zone, model.view(at, false).calendarZoneId)
        val after = at + 24L * 60 * 60 * 1000
        assertTrue(model.view(after, false).visible)
        assertNull(model.view(after, false).data)
        assertNull(model.requestClearConfirmation(after))
        assertTrue(read(model, store, after))
        assertEquals(20270104, model.view(after, false).asOfCivilDay)
        assertEquals(0L, model.view(after, false).data!!.upload)
    }

    @Test fun invalidConstructedReceiptCannotReplaceRealRowsOrFabricateMarker() {
        val store = store(); append(store, jan, 7)
        val model = newModel(); assertTrue(read(model, store, jan))
        val actual = available(store, jan)
        val day = actual.periods.getValue(TrafficHistoryPeriod.TODAY)
        fun altered(epoch: UUID = actual.dataEpoch, revision: Long = actual.revision,
                    date: Int = actual.asOfCivilDay, periodRows: TrafficHistoryPeriodView = day,
                    marker: Boolean = actual.everRecorded): TrafficHistoryLedgerView =
            TrafficHistoryLedgerView(actual.scope, epoch, revision, actual.zoneId, actual.asOfMillis,
                date, marker, actual.periods + (TrafficHistoryPeriod.TODAY to periodRows))
        val wrongTotal = TrafficHistoryPeriodView(day.firstDay, day.lastDay, 8L, day.download, day.rows)
        val duplicate = day.rows.mapValues { (_, rows) -> rows + rows }
        val wrongRows = TrafficHistoryPeriodView(day.firstDay, day.lastDay, 14L, 0, duplicate)
        val invalid = listOf(
            altered(epoch = UUID(99, 2)),
            altered(date = actual.asOfCivilDay - 1),
            altered(marker = false),
            altered(periodRows = wrongTotal, revision = actual.revision + 1),
            altered(periodRows = wrongRows, revision = actual.revision + 1),
        )
        for (fake in invalid) {
            assertFalse(model.finishRead(requireNotNull(model.beginRead()), TrafficHistoryRead.Available(fake)))
            assertEquals(7L, model.view(jan, false).data!!.upload)
            assertFalse(model.view(jan, true).canClear)
        }
    }
}
