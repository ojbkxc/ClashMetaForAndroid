package com.github.kr328.clash.core

import com.github.kr328.clash.core.bridge.GoRankingHistoryReceipt
import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test

class GoTrafficHistoryCaptureTest {
    private val scope = ConnectionScope(ConnectionEngine.GO,
        UUID.fromString("12345678-abcd-4abc-8abc-123456789012"), UUID.randomUUID(), 7L)
    private val epoch = UUID.randomUUID()
    private val base = 1_800_000_000_000L
    private val app = GoHistoryKey(GoTrafficDeltaWindow.Dimension.APPLICATION, "org.example.browser", 42)
    private val site = GoHistoryKey(GoTrafficDeltaWindow.Dimension.WEBSITE, "example.com", null)
    private val node = GoHistoryKey(GoTrafficDeltaWindow.Dimension.NODE, "leaf1", null)
    private fun sample(value: Long, serial: Long, seq: Long, at: Long, complete: Boolean = true): GoHistorySample =
        GoHistorySample(serial, seq, base - 1000L, at, complete,
            if (value == 0L) emptyMap() else listOf(app, site, node).associateWith { GoHistoryCounts(value, value * 2) })

    private fun prepare(window: GoTrafficDeltaWindow, value: Long, seq: Long, at: Long, elapsed: Long,
                        serial: Long = 1L, siteProjection: String? = "service:example", verify: Boolean = true): GoTrafficDeltaWindow.Batch? =
        window.prepare(scope, epoch, at, elapsed, sample(value, serial, seq, at),
            { name, uid -> verify && name == app.name && uid == app.uid },
            { siteProjection }, { it == node.name }, {})
    private fun ack(window: GoTrafficDeltaWindow, batch: GoTrafficDeltaWindow.Batch) {
        assertTrue(window.confirm(batch, scope, epoch, batch.sequence))
    }

    @Test fun receiptFixedInputBoundsAndNoWrongEngineRead() {
        var calls = 0
        val bytes = "fixture".toByteArray()
        val reader: (ByteArray, Long) -> ByteArray? = { profile, generation ->
            calls++
            assertEquals(scope.profileId.toString(), profile.toString(Charsets.US_ASCII))
            assertEquals(7L, generation)
            bytes
        }
        assertNull(GoRankingHistoryReceipt.read("rust", false, scope.profileId.toString(), 7, reader))
        assertNull(GoRankingHistoryReceipt.read("go", true, scope.profileId.toString(), 7, reader))
        assertNull(GoRankingHistoryReceipt.read("go", false, "malformed", 7, reader))
        assertNull(GoRankingHistoryReceipt.read("go", false, scope.profileId.toString(), 0, reader))
        assertEquals(0, calls)
        assertEquals("fixture", GoRankingHistoryReceipt.read("go", false, scope.profileId.toString(), 7, reader))
        assertEquals(1, calls)
        assertTrue(bytes.all { it == 0.toByte() })
        assertNull(GoRankingHistoryReceipt.read("go", false, scope.profileId.toString(), 7) { _, _ -> byteArrayOf(0xc3.toByte(), 0x28) })
        assertNull(GoRankingHistoryReceipt.read("go", false, scope.profileId.toString(), 7) { _, _ -> ByteArray(2*1024*1024+1) })
    }

    private fun combined(value: Long, seq: Long, historyOverride: String? = null): String {
        val rows = """[{"dimension":"app","name":"org.example.browser","uid":42,"upload":$value,"download":${value*2}},{"dimension":"site","name":"example.com","upload":$value,"download":${value*2}},{"dimension":"node","name":"leaf1","upload":$value,"download":${value*2}}]"""
        val history = historyOverride ?: """{"scope":"session-history-v1","serial":"1","sequence":"$seq","startedAtEpochMs":${base-1000},"sampledAtEpochMs":$base,"complete":true,"entries":$rows}"""
        val display = """{"scope":"session","complete":true,"entries":$rows}"""
        return """{"scope":"session-history-and-display-v1","display":$display,"history":$history}"""
    }

    @Test fun singleCombinedNativeReadReturnsIndependentDisplayAndPrivatePending() {
        val window = GoTrafficDeltaWindow(scope, epoch, "UTC", 5)
        var reads = 0
        val request = GoTrafficCaptureRequest(window, { scope }, { epoch },
            { GoTrafficCaptureRequest.CaptureClock(base, 1L) }, { _, _ -> true },
            { "service:example" }, { true }, {})
        val r = request.readRankingWith(scope.profileId.toString(), 7, { _, _ -> true }) { _, _ ->
            reads++; combined(10, 1)
        }
        assertNotNull(r)
        assertEquals("example.com", r!!.websites.single().name)
        val pending = window.pendingBatch(scope, epoch)!!
        assertEquals(5L, pending.sequence)
        assertTrue(pending.entries.isEmpty()) // first capture only baseline
        assertNull(request.readRankingWith(scope.profileId.toString(), 7, { _, _ -> true }) { _, _ ->
            reads++; combined(10, 2)
        })
        assertEquals(1, reads)
        assertSame(pending, window.pendingBatch(scope, epoch))
        assertFalse(window.confirm(pending, scope, UUID.randomUUID(), 5))
        ack(window, pending)
        val noHistory = request.readRankingWith(scope.profileId.toString(), 7, { _, _ -> true }) { _, _ ->
            reads++; combined(12, 2, "null")
        }
        assertNotNull(noHistory); assertEquals(12L, noHistory!!.websites.single().upload)
        assertEquals(2, reads)
        assertNull(window.pendingBatch(scope, epoch))
    }

    @Test fun exactDurableAckThenPositiveDeltaAndCatalogueOnly() {
        val window = GoTrafficDeltaWindow(scope, epoch, "UTC", 9)
        val b = prepare(window, 100, 1, base, 1)!!
        assertTrue(b.entries.isEmpty())
        assertNull(prepare(window, 150, 2, base+1000, 1_000_000_001))
        assertSame(b, window.pendingBatch(scope, epoch))
        assertFalse(window.confirm(b, scope, epoch, b.sequence+1))
        ack(window, b)
        val delta = prepare(window, 105, 4, base+1000, 1_000_000_001)!!
        assertEquals(10L, delta.sequence)
        assertEquals(setOf("org.example.browser", "service:example", "leaf1"), delta.entries.map { it.label }.toSet())
        assertTrue(delta.entries.all { it.upload == 5L && it.download == 10L })
        ack(window, delta)
        val changed = prepare(window, 110, 5, base+2000, 2_000_000_001, siteProjection="example.com", verify=false)!!
        assertEquals("", changed.entries.first { it.dimension == GoTrafficDeltaWindow.Dimension.WEBSITE }.label)
        assertEquals("", changed.entries.first { it.dimension == GoTrafficDeltaWindow.Dimension.APPLICATION }.label)
        assertTrue(changed.entries.all { it.upload == 5L })
    }

    @Test fun resetMissingAndNewSerialOnlyBaselineNoResurrection() {
        val window = GoTrafficDeltaWindow(scope, epoch, "UTC", 1)
        ack(window, prepare(window, 10, 1, base, 1)!!)
        val reset = prepare(window, 5, 2, base+1000, 1_000_000_001)!!
        assertTrue(reset.entries.isEmpty()); ack(window, reset)
        val after = prepare(window, 15, 3, base+2000, 2_000_000_001)!!
        assertEquals(3, after.entries.size); assertTrue(after.entries.all { it.upload == 5L }); ack(window, after)
        val missing = prepare(window, 0, 4, base+3000, 3_000_000_001)!!
        assertTrue(missing.entries.isEmpty()); ack(window, missing)
        val reappear = prepare(window, 25, 5, base+4000, 4_000_000_001)!!
        assertTrue(reappear.entries.isEmpty()); ack(window, reappear)
        val newSession = prepare(window, 500, 1, base+5000, 5_000_000_001, serial=2)!!
        assertTrue(newSession.entries.isEmpty()); ack(window, newSession)
        assertNull(prepare(window, 600, 7, base+6000, 6_000_000_001, serial=1))
        val next = prepare(window, 501, 2, base+6000, 6_000_000_001, serial=2)!!
        assertEquals(3, next.entries.size); assertTrue(next.entries.all { it.upload == 1L })
    }

    @Test fun newlyObservedRawKeysAreCountedOnlyAsUnknownUntilVerifiedAcrossSamples() {
        val window = GoTrafficDeltaWindow(scope, epoch, "UTC", 1)
        ack(window, prepare(window, 10, 1, base, 1)!!)
        val source = sample(11, 1, 2, base+1000)
        val newKeys = listOf(
            GoHistoryKey(GoTrafficDeltaWindow.Dimension.APPLICATION, "org.other.browser", 43),
            GoHistoryKey(GoTrafficDeltaWindow.Dimension.WEBSITE, "another.dev", null),
            GoHistoryKey(GoTrafficDeltaWindow.Dimension.NODE, "leaf2", null),
        )
        val added = GoHistorySample(1, 2, source.startedAt, source.sampledAt, true,
            source.rows + newKeys.associateWith { GoHistoryCounts(4L, 8L) })
        val batch = window.prepare(scope, epoch, base+1000, 1_000_000_001, added,
            { _, _ -> true }, { "service:example" }, { true }, {})!!
        assertEquals(6, batch.entries.size)
        assertEquals(3, batch.entries.count { it.label.isEmpty() && it.upload == 4L })
        assertEquals(3, batch.entries.count { it.label.isNotEmpty() && it.upload == 1L })
        ack(window, batch)
    }

    @Test fun crossDayClockDiscontinuityAndClearCannotBackfill() {
        val midnight = (base / 86_400_000L + 1) * 86_400_000L
        val window = GoTrafficDeltaWindow(scope, epoch, "UTC", 1)
        ack(window, prepare(window, 100, 1, midnight-1000, 1)!!)
        val cross = prepare(window, 200, 2, midnight+1000, 2_000_000_001)!!
        assertTrue(cross.entries.isEmpty()); ack(window, cross)
        val jump = prepare(window, 300, 3, midnight+60_000, 3_000_000_001)!!
        assertTrue(jump.entries.isEmpty()); ack(window, jump)
        val next = prepare(window, 302, 4, midnight+61_000, 4_000_000_001)!!
        assertEquals(3, next.entries.size); assertTrue(next.entries.all { it.upload == 2L })
        val clearedEpoch = UUID.randomUUID()
        assertFalse(window.confirm(next, scope, clearedEpoch, next.sequence))
        val fresh = GoTrafficDeltaWindow(scope, clearedEpoch, "UTC", 1)
        val b = fresh.prepare(scope, clearedEpoch, midnight+61_000, 4_000_000_001,
            sample(302, 1, 4, midnight+61_000), { _, _ -> true }, { "service:example" }, { true }, {})!!
        assertTrue(b.entries.isEmpty())
    }

    @Test fun malformedHistoryDoesNotBecomeAnEmptySourceOrChangeDisplay() {
        val malformed = """{"scope":"session-history-v1","serial":"1","sequence":"1","startedAtEpochMs":${base-1000},"sampledAtEpochMs":$base,"complete":true,"entries":[{"dimension":"app","name":"org.example.browser","uid":42,"upload":1,"download":0}]}"""
        assertNull(GoTrafficHistoryParser.combined(combined(10, 1, malformed), {})!!.history)
        val good = GoTrafficHistoryParser.combined(combined(10, 1), {})!!.history!!
        assertEquals(3, good.rows.size)
        val repeated = combined(10, 1).replace("\"dimension\":\"node\"", "\"dimension\":\"app\"")
        assertNull(GoTrafficHistoryParser.combined(repeated, {})!!.history)
        val window = GoTrafficDeltaWindow(scope, epoch, "UTC", 1)
        var valid = true
        val request = GoTrafficCaptureRequest(window, { if (valid) scope else null }, { epoch },
            { GoTrafficCaptureRequest.CaptureClock(base, 1) }, { _, _ -> valid=false; true },
            { "service:example" }, { true }, {})
        assertNull(request.readRankingWith(scope.profileId.toString(), 7, { _, _ -> true }) { _, _ -> combined(10, 1) })
        assertNull(window.pendingBatch(scope, epoch)) // final scope recheck discards unpublished batch
    }
}
