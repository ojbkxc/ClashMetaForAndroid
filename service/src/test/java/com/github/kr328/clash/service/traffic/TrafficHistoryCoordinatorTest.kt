package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import org.junit.Assert.*
import org.junit.Test
import java.io.IOException
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

class TrafficHistoryCoordinatorTest {
    private val wall = 1_800_000_000_000L
    private val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 1), UUID(0, 2), 1L)
    private val selected = TrafficHistoryScope(scope.engine, scope.profileId)
    private val view = UUID(0, 3)
    private val zone = "UTC"
    private class Blobs : TrafficHistoryBlobs {
        val data = HashMap<TrafficHistoryScope, ByteArray>()
        var writes = 0
        var failAfter = false
        var failBefore = false
        var onReplace: (() -> Unit)? = null
        override fun read(scope: TrafficHistoryScope) = data[scope]?.copyOf()
        override fun delete(scope: TrafficHistoryScope): Boolean { data.remove(scope); return true }
        override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) {
            if (failBefore) throw IOException("fixture")
            data[scope] = bytes.copyOf(); writes++
            onReplace?.invoke()
            if (failAfter) throw IOException("fixture")
        }
    }
    private class Fixture(val blobs: Blobs = Blobs()) {
        val coordinator = TrafficHistoryCoordinator(TrafficHistoryStore(blobs))
        var ack = 0
    }
    private fun open(f: Fixture, selected: TrafficHistoryScope = this.selected, now: Long = 0) =
        f.coordinator.open(view, selected, now)
    private fun prepare(f: Fixture, at: Long = 0, ready: ConnectionScope? = scope,
                        selected: TrafficHistoryScope? = this.selected) =
        f.coordinator.preflight(view, selected, ready, zone, wall + at, at, at * 1_000_000L)
    private fun receipt(f: Fixture, permit: TrafficHistoryCoordinator.Permit, at: Long = 0,
                        count: Long = 7, accept: Boolean = true,
                        scope: ConnectionScope = permit.lease.scope, sequence: Long = permit.sequence): TrafficHistoryCoordinator.SourceReceipt {
        val entries = if (count == 0L) emptyList() else listOf(
            TrafficHistoryDelta(TrafficHistoryDimension.APPLICATION, "com.example.fixture", count, 0),
            TrafficHistoryDelta(TrafficHistoryDimension.WEBSITE, "service:fixture", count, 0),
            TrafficHistoryDelta(TrafficHistoryDimension.NODE, "Fixture", count, 0),
        )
        val batch = TrafficHistoryBatch(scope, permit.lease.dataEpoch, sequence, wall + at, at * 1_000_000L, zone, entries)
        return TrafficHistoryCoordinator.SourceReceipt(batch) { s, epoch, seq ->
            assertEquals(scope, s); assertEquals(permit.lease.dataEpoch, epoch); assertEquals(sequence, seq)
            f.ack++; accept
        }
    }
    private fun complete(f: Fixture, p: TrafficHistoryCoordinator.Permit, at: Long = 0,
                         ready: ConnectionScope? = scope, r: TrafficHistoryCoordinator.SourceReceipt = receipt(f, p, at),
                         now: () -> ConnectionScope? = { ready }) =
        f.coordinator.complete(p, selected, ready, r, wall + at, at, now)
    private fun ledger(f: Fixture, at: Long = 0) =
        (f.coordinator.readAll(selected, selected, wall + at) as TrafficHistoryRead.Available).ledger
    private fun total(l: TrafficHistoryLedgerView) = l.periods.getValue(TrafficHistoryPeriod.TODAY).upload

    private fun withBuffer(f: Fixture, at: Long) = f.coordinator.preflightWithRenewal(
        view, selected, scope, zone, wall + at, at, at * 1_000_000L, allowRustBuffer = true,
    ).permit

    @Test fun volatilePollsShareOneStorageSequenceAndNeverWriteOrAck() {
        val f = Fixture()
        assertTrue(open(f))
        val first = withBuffer(f, 0)!!
        assertFalse(first.bufferOnly)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, complete(f, first, r = receipt(f, first, count = 0)))
        repeat(9) {
            val at = (it + 1) * 3000L
            assertNull(withBuffer(f, at - 1))
            val p = withBuffer(f, at)!!
            assertTrue(p.bufferOnly)
            assertEquals(2L, p.sequence)
            assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, p, at))
            assertTrue(f.coordinator.finishObservation(p, selected, scope, at) { true })
            assertFalse(f.coordinator.finishObservation(p, selected, scope, at) { error("duplicate") })
        }
        assertEquals(1, f.blobs.writes)
        assertEquals(1, f.ack)
        val due = withBuffer(f, 30000)!!
        assertFalse(due.bufferOnly)
        assertEquals(2L, due.sequence)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, complete(f, due, 30000))
        assertEquals(2, f.blobs.writes)
        assertEquals(2, f.ack)
        assertEquals(7L, total(ledger(f, 30000)))
    }

    @Test fun noVolatileCommitAfterViewClosedOrGenerationChanged() {
        for (close in listOf(false, true)) {
            val f = Fixture()
            open(f)
            val p = withBuffer(f, 0)!!
            complete(f, p, r = receipt(f, p, count = 0))
            val next = withBuffer(f, 3000)!!
            if (close) f.coordinator.close(view)
            val active = if (close) scope else scope.copy(generation = 2)
            assertFalse(f.coordinator.finishObservation(next, selected, active, 3000) { error("stale") })
            assertEquals(1, f.blobs.writes)
        }
    }

    @Test fun foregroundOnlyCadenceNoNewSourceUntilSettled() {
        val f = Fixture()
        assertNull(prepare(f)); assertTrue(open(f))
        val p = prepare(f)!!; assertNull(prepare(f, 1))
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, complete(f, p, at = 1, r = receipt(f, p, count = 0)))
        repeat(9) { assertNull(prepare(f, (it + 1) * 3000L)) }
        val next = prepare(f, 30_000)!!; assertEquals(2L, next.sequence)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, complete(f, next, 30_000))
        assertEquals(2, f.ack); assertEquals(2, f.blobs.writes)
        assertEquals(7L, total(ledger(f, 30_000)))
    }

    @Test fun lateCloseAndSupersededTicketCannotPersistOrAck() {
        val f = Fixture(); open(f)
        val p = prepare(f)!!; f.coordinator.close(view)
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, p))
        assertEquals(0, f.blobs.writes); assertEquals(0, f.ack)
        open(f, now = 1)
        val next = prepare(f, 1)!!
        assertNull(f.coordinator.currentDataEpoch(p, selected, scope, 1))
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, p, 1))
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, complete(f, next, 1))
    }

    @Test fun staleProfileEngineGenerationOrForgedSequenceDenied() {
        for (changed in listOf(scope.copy(profileId = UUID(0, 10)), scope.copy(engine = ConnectionEngine.GO),
            scope.copy(generation = 2), scope.copy(ownerEpoch = UUID(0, 11)))) {
            val f = Fixture(); open(f)
            val p = prepare(f)!!
            assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, p, ready = changed))
            assertEquals(0, f.blobs.writes); assertEquals(0, f.ack)
        }
        val f = Fixture(); open(f); val p = prepare(f)!!
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, p, r = receipt(f, p, sequence = 2)))
        assertEquals(0, f.blobs.writes)
    }

    @Test fun readyLostDuringAdmittedCommitKeepsOldScopeHistoryWithoutSourceAck() {
        val f = Fixture(); open(f); val p = prepare(f)!!
        val ready = AtomicReference<ConnectionScope?>(scope)
        f.blobs.onReplace = { ready.set(null) }
        assertEquals(TrafficHistoryCoordinator.Outcome.DURABLE_SOURCE_RETIRED,
            complete(f, p, now = ready::get))
        assertEquals(0, f.ack); assertEquals(7L, total(ledger(f)))
        assertNull(prepare(f, 1, ready = null))
        assertSame(TrafficHistoryRead.Unavailable, f.coordinator.readAll(selected,
            selected.copy(profileId = UUID(0, 10)), wall))
    }

    @Test fun uncertainCommitExactOneRetryDoesNotDuplicateOrRequery() {
        val f = Fixture(); open(f); val p = prepare(f)!!
        f.blobs.failAfter = true
        assertEquals(TrafficHistoryCoordinator.Outcome.RETRY_EXACT, complete(f, p))
        assertEquals(0, f.ack); assertNull(prepare(f, 1))
        f.blobs.failAfter = false
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED,
            f.coordinator.retry(view, selected, scope, wall + 2, 2) { scope })
        assertEquals(1, f.ack); assertEquals(1, f.blobs.writes)
        assertEquals(7L, total(ledger(f, 2)))
        assertNull(f.coordinator.retry(view, selected, scope, wall + 3, 3) { scope })
    }

    @Test fun unavailableRetryBoundedAndResetsSource() {
        val f = Fixture(); open(f); val p = prepare(f)!!
        f.blobs.failBefore = true
        assertEquals(TrafficHistoryCoordinator.Outcome.RETRY_EXACT, complete(f, p))
        assertEquals(TrafficHistoryCoordinator.Outcome.RETIRED,
            f.coordinator.retry(view, selected, scope, wall + 1, 1) { scope })
        assertNull(f.coordinator.retry(view, selected, scope, wall + 2, 2) { scope })
        assertEquals(0, f.ack); assertEquals(0, f.blobs.writes)
        f.blobs.failBefore = false
        val next = prepare(f, 3)!!; assertNotSame(p.lease, next.lease)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, complete(f, next, 3))
    }

    @Test fun expireNeverResurrectsPermitOrOfflineView() {
        val f = Fixture(); open(f); val p = prepare(f)!!
        assertNull(f.coordinator.currentDataEpoch(p, selected, scope, 30_001))
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, p, 30_001))
        assertNull(prepare(f, 45_001)); assertEquals(0, f.ack)
        assertEquals(0, f.blobs.writes)
    }

    @Test fun clearExactReceiptFencesInflightAndKeepsOfflineMarker() {
        val f = Fixture(); open(f); val p = prepare(f)!!
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, complete(f, p))
        val before = ledger(f); val next = prepare(f, 30_000)!!
        val cleared = f.coordinator.clear(selected, selected, before.dataEpoch, before.revision, wall + 30_000)
            as TrafficHistoryClearResult.Cleared
        assertTrue(cleared.ledger.everRecorded)
        assertEquals(before.revision + 1, cleared.ledger.revision)
        assertNotEquals(before.dataEpoch, cleared.ledger.dataEpoch)
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, next, 30_000))
        val restarted = Fixture(f.blobs)
        val durable = ledger(restarted, 30_000)
        assertEquals(cleared.ledger.dataEpoch, durable.dataEpoch)
        assertEquals(0L, total(durable)); assertEquals(1, f.ack)
    }

    @Test fun clearRacingAdmittedCommitUsesExactRevisionAndNoOldAckOnNextScope() {
        val f = Fixture(); open(f); val first = prepare(f)!!
        complete(f, first); val observed = ledger(f)
        val next = prepare(f, 30_000)!!
        val entered = CountDownLatch(1); val release = CountDownLatch(1)
        val commitOutcome = AtomicReference<TrafficHistoryCoordinator.Outcome>()
        f.blobs.onReplace = {
            entered.countDown()
            assertTrue(release.await(3, TimeUnit.SECONDS))
        }
        val commitThread = Thread { commitOutcome.set(complete(f, next, 30_000)) }.apply { start() }
        assertTrue(entered.await(3, TimeUnit.SECONDS))
        val clearOutcome = AtomicReference<TrafficHistoryClearResult>()
        val clearThread = Thread {
            clearOutcome.set(f.coordinator.clear(selected, selected, observed.dataEpoch, observed.revision, wall + 30_000))
        }.apply { start() }
        release.countDown()
        commitThread.join(3000); clearThread.join(3000)
        assertFalse(commitThread.isAlive); assertFalse(clearThread.isAlive)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, commitOutcome.get())
        assertSame(TrafficHistoryClearResult.Stale, clearOutcome.get())
        val fresh = ledger(f, 30_000)
        f.blobs.onReplace = null
        assertTrue(f.coordinator.clear(selected, selected, fresh.dataEpoch, fresh.revision, wall + 30_000)
            is TrafficHistoryClearResult.Cleared)
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, next, 30_000))
        assertEquals(0L, total(ledger(f, 30_000)))
    }

    @Test fun acknowledgementFailureNotRetriedAsNewBytes() {
        val f = Fixture(); open(f); val p = prepare(f)!!
        assertEquals(TrafficHistoryCoordinator.Outcome.DURABLE_SOURCE_RETIRED,
            complete(f, p, r = receipt(f, p, accept = false)))
        assertEquals(7L, total(ledger(f))); assertEquals(1, f.ack)
        val restarted = Fixture(f.blobs); open(restarted, now = 30_000)
        val next = prepare(restarted, 30_000)!!
        assertEquals(2L, next.sequence)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED,
            complete(restarted, next, 30_000, r = receipt(restarted, next, 30_000, count = 0)))
        assertEquals(7L, total(ledger(restarted, 30_000)))
    }
    @Test fun explicitRemovedProfileCleanupBothEnginesOnlyAndRetiresLateWork() {
        val f = Fixture()
        val removed = scope.profileId
        val other = UUID(0, 99)
        val current = TrafficHistoryStore(f.blobs, 0)
        for (engine in ConnectionEngine.values()) for (profile in listOf(removed, other)) {
            val s = scope.copy(engine = engine, profileId = profile)
            val lease = current.activate(s, zone, wall)!!
            assertEquals(TrafficHistoryCommit.APPLIED, current.append(lease,
                TrafficHistoryBatch(s, lease.dataEpoch, 1, wall, 0, zone,
                    TrafficHistoryDimension.values().map { TrafficHistoryDelta(it, "", 3, 0) }), wall))
        }
        open(f, now = 30_000); val p = prepare(f, 30_000)!!
        assertTrue(f.coordinator.deleteProfile(removed))
        for (engine in ConnectionEngine.values()) {
            assertSame(TrafficHistoryRead.Missing, current.readAll(TrafficHistoryScope(engine, removed), wall))
            assertTrue(current.readAll(TrafficHistoryScope(engine, other), wall) is TrafficHistoryRead.Available)
        }
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, complete(f, p, 30_000))
    }

    @Test fun viewRenewalRequiresExactCurrentScopeAndSurvivesCadenceWithoutPermit() {
        val f = Fixture(); open(f)
        val first = f.coordinator.preflightWithRenewal(view, selected, scope, zone, wall, 0, 0)
        assertNotNull(first.renewal); assertNotNull(first.permit)
        assertTrue(f.coordinator.renewalCurrent(first.renewal!!, selected, scope, 0))
        complete(f, first.permit!!)
        val second = f.coordinator.preflightWithRenewal(view, selected, scope, zone, wall + 3_000, 3_000, 3_000_000_000L)
        assertNull(second.permit); assertNotNull(second.renewal)
        assertFalse(f.coordinator.renewalCurrent(first.renewal, selected, scope, 3_000))
        assertTrue(f.coordinator.renewalCurrent(second.renewal!!, selected, scope, 3_000))
        assertFalse(f.coordinator.renewalCurrent(second.renewal, selected, scope.copy(generation = 2), 3_001))
        assertFalse(f.coordinator.renewalCurrent(second.renewal, selected, scope, 48_001))
        val expired = f.coordinator.preflightWithRenewal(view, selected, scope, zone, wall + 48_002, 48_002, 48_002_000_000L)
        assertNull(expired.renewal); assertNull(expired.permit)
        assertEquals(1, f.blobs.writes)
    }

}
