package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionSampleToken
import com.github.kr328.clash.core.model.ConnectionScope
import java.time.Instant
import java.util.UUID
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test

class RustTrafficDeltaWindowTest {
    private fun id(n: Long) = UUID(0, n)
    private val scope = ConnectionScope(ConnectionEngine.RUST, id(1), id(2), 7L)
    private val epoch = id(3)
    private val startWall = Instant.parse("2026-12-29T15:59:58Z").toEpochMilli()
    private val window = RustTrafficDeltaWindow(scope, epoch, "Asia/Shanghai", firstSequence = 1L)
    private var sample = 10L
    private val dimensions = RustTrafficDeltaWindow.Dimension.entries

    private fun row(n: Long, up: Long?, down: Long?, domain: String = "sub.fixture.test",
        process: String = "com.fixture.app", uid: Int = 10001, leaf: String = "line 1"
    ) = buildJsonObject {
        put("id", id(n).toString())
        if (up != null) put("upload", up)
        if (down != null) put("download", down)
        putJsonArray("chains") { add(leaf); add("group") }
        putJsonObject("metadata") {
            put("type", "Inner"); put("network", "tcp"); put("host", domain)
            put("dnsMode", "normal")
            put("process", process); put("uid", uid)
            put("processPath", "/private/token"); put("inboundUser", "secret")
        }
    }

    private fun envelope(rows: List<JsonObject>) = buildJsonObject {
        put("uploadTotal", 0L); put("downloadTotal", 0L); put("memory", 0L)
        put("connections", JsonArray(rows))
    }
    private fun prepare(
        rows: List<JsonObject>, sec: Long,
        w: RustTrafficDeltaWindow = window,
        current: ConnectionScope? = scope,
        dataEpoch: UUID = epoch,
        wallMillis: Long = startWall + sec * 1000L,
        token: ConnectionSampleToken = ConnectionSampleToken(scope, id(sample++), sec * 1_000_000_000L),
        site: (String) -> String? = { host -> "fixture.test".takeIf { host.endsWith(".fixture.test") } },
        node: (String) -> Boolean = { it == "line 1" },
        checkpoint: () -> Unit = {},
    ) = w.prepare(token, current, dataEpoch, wallMillis, envelope(rows),
        { name, uid -> name == "com.fixture.app" && uid == 10001 }, site, node, checkpoint)

    private fun commit(
        rows: List<JsonObject>, sec: Long,
        w: RustTrafficDeltaWindow = window,
        dataEpoch: UUID = epoch,
        wallMillis: Long = startWall + sec * 1000L,
        tokenScope: ConnectionScope = scope,
        site: (String) -> String? = { host -> "fixture.test".takeIf { host.endsWith(".fixture.test") } },
        node: (String) -> Boolean = { it == "line 1" },
    ): RustTrafficDeltaWindow.Batch {
        val batch = prepare(rows, sec, w, tokenScope, dataEpoch, wallMillis,
            ConnectionSampleToken(tokenScope, id(sample++), sec * 1_000_000_000L), site, node)!!
        assertTrue(batch.partial)
        assertTrue(w.confirm(batch, tokenScope, dataEpoch, batch.sequence))
        return batch
    }

    private fun sums(batch: RustTrafficDeltaWindow.Batch, up: Long, down: Long) {
        for (dim in dimensions) {
            assertEquals(up, batch.entries.filter { it.dimension == dim }.sumOf { it.upload })
            assertEquals(down, batch.entries.filter { it.dimension == dim }.sumOf { it.download })
        }
    }

    private fun observe(rows: List<JsonObject>, sec: Long) {
        val batch = window.prepare(ConnectionSampleToken(scope, id(sample++), sec * 1_000_000_000L),
            scope, epoch, startWall + sec * 1000, envelope(rows), { _, _ -> true },
            { "fixture.test" }, { true }, bufferOnly = true)!!
        assertTrue(batch.entries.isEmpty())
        assertNull(window.pendingBatch(scope, epoch))
        assertFalse(window.confirm(batch, scope, epoch, batch.sequence))
        assertFalse(window.acceptObservation(scope, id(999), batch.sequence, sec * 1000))
        assertFalse(window.acceptObservation(scope, epoch, batch.sequence, sec * 1000 + 1))
        assertTrue(window.acceptObservation(scope, epoch, batch.sequence, sec * 1000))
        assertFalse(window.acceptObservation(scope, epoch, batch.sequence, sec * 1000))
    }

    @Test fun closedBetweenWritesAndReappearingFlowsCountOnlyConsecutiveDeltasOnce() {
        commit(emptyList(), 5)
        observe(listOf(row(30, 100, 200)), 8)
        observe(listOf(row(30, 104, 210)), 11)
        observe(emptyList(), 14)
        observe(listOf(row(30, 200, 500)), 17)
        observe(listOf(row(30, 203, 520)), 20)
        val due = commit(emptyList(), 35)
        assertEquals(2L, due.sequence)
        sums(due, 7, 30)
        assertEquals(3, due.entries.size)
        sums(commit(emptyList(), 65), 0, 0)
    }

    @Test fun idleSamplesAndDiscardedWritesPreserveAcceptedTotalsOnly() {
        commit(listOf(row(30, 10, 20)), 5)
        observe(listOf(row(30, 15, 27)), 8)
        observe(listOf(row(30, 15, 27)), 11)
        val discarded = prepare(listOf(row(30, 99, 100)), 14)!!
        window.discardUnpublished(discarded)
        observe(emptyList(), 17)
        observe(emptyList(), 20)
        observe(listOf(row(30, 200, 300)), 23)
        sums(commit(listOf(row(30, 202, 303)), 35), 7, 10)
        sums(commit(emptyList(), 65), 0, 0)
    }

    @Test fun volatileDeltasNeverCrossLocalMidnightOrClear() {
        commit(listOf(row(30, 1, 1)), 86390)
        observe(listOf(row(30, 3, 6)), 86395)
        observe(listOf(row(30, 30, 60)), 86402)
        observe(listOf(row(30, 33, 62)), 86405)
        val pending = prepare(listOf(row(30, 34, 65)), 86420)!!
        sums(pending, 4, 5)
        assertEquals(startWall + 86395 * 1000L, pending.priorCapturedAtMillis)
        for (dim in dimensions) {
            assertEquals(2L, pending.priorEntries.filter { it.dimension == dim }.sumOf { it.upload })
            assertEquals(5L, pending.priorEntries.filter { it.dimension == dim }.sumOf { it.download })
        }
        assertSame(pending, window.pendingBatch(scope, epoch))
        assertNull(window.pendingBatch(scope.copy(generation = 8), epoch))
        assertFalse(window.confirm(pending, scope, id(999), pending.sequence))
        assertTrue(window.confirm(pending, scope, epoch, pending.sequence))
        assertFalse(window.confirm(pending, scope, epoch, pending.sequence))
        observe(listOf(row(30, 90, 100)), 86423)
        val next = id(4)
        assertNull(prepare(emptyList(), 86450, dataEpoch = next))
        val cleared = RustTrafficDeltaWindow(scope, next, "Asia/Shanghai", firstSequence = 1L)
        sums(commit(listOf(row(30, 96, 150)), 86450, cleared, next), 0, 0)
    }

    @Test fun bufferedOverflowCannotCorruptEarlierTotals() {
        commit(listOf(row(30, 0, 0), row(31, 0, 0)), 5)
        observe(listOf(row(30, Long.MAX_VALUE, 1), row(31, 0, 0)), 8)
        assertNull(prepare(listOf(row(31, 1, 0)), 35))
        assertNull(window.pendingBatch(scope, epoch))
        sums(commit(emptyList(), 36), Long.MAX_VALUE, 1)
    }

    @Test fun initialAndNewTrackersAreBaselinesZeroRowsAreRetainedNoDoubleCounting() {
        val a = commit(listOf(row(30, 100, 200), row(31, 0, 0)), 0)
        assertTrue(a.entries.isEmpty()); assertEquals(1L, a.sequence)
        val b = commit(listOf(row(30, 108, 203), row(31, 10, 20), row(32, 999, 999)), 1)
        sums(b, 18, 23)
        assertEquals(setOf("com.fixture.app", "fixture.test", "line 1"), b.entries.map { it.label }.toSet())
        assertEquals(2L, b.sequence)
        // A native node total, raw host, full chain, URL and id never leave the batch.
        assertFalse(b.toString().contains("fixture"))
        assertFalse(b.entries.toString().contains("fixture"))
        val c = commit(listOf(row(30, 108, 203)), 2)
        assertTrue(c.entries.isEmpty()) // midnight baseline
        val d = commit(listOf(row(30, 108, 203)), 3)
        sums(d, 0, 0)
    }

    @Test fun clearScopeAndLateReceiptFencePreventReintroducingHistoricalCounters() {
        commit(listOf(row(30, 1, 1)), 0)
        val pending = prepare(listOf(row(30, 2, 3)), 1)!!
        sums(pending, 1, 2)
        val clearEpoch = id(4)
        assertNull(window.pendingBatch(scope, clearEpoch))
        assertFalse(window.confirm(pending, scope, clearEpoch, pending.sequence))
        val cleared = RustTrafficDeltaWindow(scope, clearEpoch, "Asia/Shanghai", firstSequence = 1L)
        assertTrue(commit(listOf(row(30, 2, 3)), 1, cleared, clearEpoch).entries.isEmpty())
        assertTrue(commit(listOf(row(30, 3, 5)), 2, cleared, clearEpoch).entries.isEmpty())
        sums(commit(listOf(row(30, 5, 6)), 3, cleared, clearEpoch), 2, 1)
        val changed = scope.copy(ownerEpoch = id(5), generation = 1)
        assertNull(prepare(listOf(row(30, 100, 100)), 4, current = changed))
        val restarted = RustTrafficDeltaWindow(changed, clearEpoch, "Asia/Shanghai", firstSequence = 1L)
        assertTrue(commit(listOf(row(30, 500, 500)), 4, restarted, clearEpoch, tokenScope = changed).entries.isEmpty())
        sums(commit(listOf(row(30, 503, 505)), 5, restarted, clearEpoch, tokenScope = changed), 3, 5)
    }

    @Test fun failedOrAmbiguousWriteRetainsExactPendingBatchAndOnlyConfirmedReceiptAdvances() {
        commit(listOf(row(40, 0, 0)), 0)
        val b = prepare(listOf(row(40, 8, 6)), 1)!!
        sums(b, 8, 6)
        assertSame(b, window.pendingBatch(scope, epoch))
        assertFalse(window.confirm(b, scope, epoch, b.sequence + 1))
        assertNull(prepare(listOf(row(40, 10, 10)), 2))
        assertSame(b, window.pendingBatch(scope, epoch)) // retry exact same content/token
        assertTrue(window.confirm(b, scope, epoch, b.sequence)) // durable readback only
        assertFalse(window.confirm(b, scope, epoch, b.sequence))
        assertNull(window.pendingBatch(scope, epoch))
        assertTrue(commit(listOf(row(40, 10, 10)), 2).entries.isEmpty())
        sums(commit(listOf(row(40, 11, 11)), 3), 1, 1)
        assertNull(prepare(listOf(row(40, 99, 99)), 3)) // stale monotonic receipt
    }

    @Test fun missingResetAndReappearingIdsNeverRecirculateOldCumulativeTraffic() {
        commit(listOf(row(50, 100, 100)), 5)
        sums(commit(listOf(row(50, 110, 120)), 6), 10, 20)
        // Reset is ambiguous; suppress both directions, maintain high-water.
        sums(commit(listOf(row(50, 3, 125)), 7), 0, 0)
        sums(commit(listOf(row(50, 110, 126)), 8), 0, 1)
        sums(commit(emptyList(), 9), 0, 0)
        sums(commit(listOf(row(50, 140, 140)), 10), 0, 0)
        sums(commit(listOf(row(50, null, 142)), 11), 0, 0)
        sums(commit(listOf(row(50, 141, 142)), 12), 0, 0)
        sums(commit(listOf(row(50, 146, 150)), 13), 5, 8)
    }

    @Test fun privacyUnknownAndChangedLabelsStillConserveEveryDimension() {
        val raw = row(60, 0, 0, domain = "192.0.2.53", process = "com.unverified.app", leaf = "anytls://private@node")
        commit(listOf(raw, row(61, 0, 0)), 5, site = { "service:fixture" }, node = { true })
        val b = commit(listOf(row(60, 3, 5, domain = "192.0.2.53",
            process = "com.unverified.app", leaf = "anytls://private@node"),
            row(61, 4, 6, process = "com.unverified.app", leaf = "line 2")), 6,
            site = { "service:fixture" }, node = { true })
        sums(b, 7, 11)
        assertTrue(b.entries.none { it.label.contains("192.") || it.label.contains("private") || it.label.contains("unverified") })
        assertEquals(7L, b.entries.single { it.dimension == RustTrafficDeltaWindow.Dimension.APPLICATION }.upload)
        assertEquals(setOf("", "service:fixture"), b.entries.filter { it.dimension == RustTrafficDeltaWindow.Dimension.WEBSITE }.map { it.label }.toSet())
        assertEquals("", b.entries.single { it.dimension == RustTrafficDeltaWindow.Dimension.NODE }.label)
    }

    @Test fun clockJumpAndMidnightDropAmbiguousCrossBoundaryBytes() {
        commit(listOf(row(70, 10, 20)), 1)
        sums(commit(listOf(row(70, 30, 50)), 2), 0, 0)
        sums(commit(listOf(row(70, 33, 55)), 3), 3, 5)
        sums(commit(listOf(row(70, 40, 60)), 4, wallMillis = startWall + 60_000L), 0, 0)
        assertNull(prepare(listOf(row(70, 45, 65)), 5))
        sums(commit(listOf(row(70, 50, 70)), 6, wallMillis = startWall + 62_000L), 10, 10)
    }

    @Test fun malformedDuplicateOverflowCancelAnd4096RowLimitAreAtomic() {
        commit(listOf(row(80, 0, 0), row(81, 0, 0)), 5)
        for (bad in listOf(listOf(row(80, -1, 0)), listOf(row(80, 1, 1), row(80, 1, 1)),
            List(4097) { row(100L+it, 1, 1) })) {
            try { prepare(bad, 6); fail("invalid snapshot accepted") } catch (_: RustControlException) {}
            assertNull(window.pendingBatch(scope, epoch))
        }
        assertNull(prepare(listOf(row(80, Long.MAX_VALUE, 0), row(81, 1, 0)), 6))
        assertNull(window.pendingBatch(scope, epoch))
        try { prepare(listOf(row(80, 1, 1)), 6, checkpoint = { throw IllegalStateException("fixture cancellation") }); fail() }
        catch (_: IllegalStateException) {}
        assertNull(window.pendingBatch(scope, epoch))
        sums(commit(listOf(row(80, 4, 2), row(81, 5, 3)), 6), 9, 5)
    }

    @Test fun observed20_500_4096ScaleConservesCountsAndDistinctSampleSequence() {
        for (count in listOf(20, 500, 4096)) {
            val w = RustTrafficDeltaWindow(scope, epoch, "Asia/Shanghai", firstSequence = 1L)
            assertTrue(commit(List(count) { row(100L+it, 0, 0) }, 5, w).entries.isEmpty())
            val b = commit(List(count) { row(100L+it, 5, 7) }.reversed(), 6, w)
            sums(b, count*5L, count*7L)
            assertEquals(2L, b.sequence); assertEquals(3, b.entries.size)
        }
    }

    @Test fun sameDurableLeaseCanResumeExactNextSequenceOnlyWithFreshBaseline() {
        val b = commit(listOf(row(90, 3, 4)), 5)
        assertEquals(1L, b.sequence)
        val resumed = RustTrafficDeltaWindow(scope, epoch, "Asia/Shanghai", firstSequence = 2L)
        val first = commit(listOf(row(90, 8, 11)), 6, resumed)
        assertEquals(2L, first.sequence)
        assertTrue(first.entries.isEmpty())
        val next = commit(listOf(row(90, 12, 16)), 7, resumed)
        assertEquals(3L, next.sequence)
        sums(next, 4, 5)
    }

    @Test fun distinctLabels4096AndRetiredIdCapacityNeverReintroduceFirstCumulativeBytes() {
        val size = 4096
        fun unique(first: Long, count: Long) = List(size) {
            row(first + it, count, count, domain = "site$it.test", leaf = "node $it")
        }
        val w = RustTrafficDeltaWindow(scope, epoch, "Asia/Shanghai", firstSequence = 1L)
        assertTrue(commit(unique(100, 0), 5, w, site = { it }, node = { true }).entries.isEmpty())
        val first = commit(unique(100, 1), 6, w, site = { it }, node = { true })
        sums(first, size.toLong(), size.toLong())
        assertEquals(2 * size + 1, first.entries.size)
        assertTrue(first.entries.size <= 3 * size)
        // More than twice the live-set capacity over three disjoint samples.
        assertTrue(commit(unique(10_000, 100), 7, w, site = { it }, node = { true }).entries.isEmpty())
        assertTrue(commit(unique(20_000, 200), 8, w, site = { it }, node = { true }).entries.isEmpty())
        assertTrue(commit(unique(100, 500), 9, w, site = { it }, node = { true }).entries.isEmpty())
        sums(commit(unique(100, 502), 10, w, site = { it }, node = { true }), 2 * size.toLong(), 2 * size.toLong())
    }


    @Test fun realFixedOffsetAndUnknownTimezoneNeverFallBackToWrongDay() {
        val fixed = RustTrafficDeltaWindow(scope, epoch, "UTC+08:00", firstSequence = 1L)
        commit(listOf(row(95, 0, 0)), 1, fixed)
        sums(commit(listOf(row(95, 10, 10)), 2, fixed), 0, 0)
        sums(commit(listOf(row(95, 13, 14)), 3, fixed), 3, 4)
        for (bad in listOf("Unknown/Fixture", "GMT+24:00", "+18:01", "+08:70")) {
            try {
                RustTrafficDeltaWindow(scope, epoch, bad, firstSequence = 1L)
                fail("invalid timezone accepted")
            } catch (_: IllegalArgumentException) {}
        }
    }

}
