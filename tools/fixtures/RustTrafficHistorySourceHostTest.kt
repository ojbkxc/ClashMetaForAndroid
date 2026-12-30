package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.core.rust.RustTrafficCaptureRequest
import kotlinx.serialization.json.*
import java.io.IOException
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test

/**
 * Host-only combined-module synthetic fixture. Compile actual core parser,
 * same-response request, bounded window, service source and durable
 * authority together; test-only access to internal raw receipt/observe.
 * Android module's public source exposes only the aggregated batch.
 */
class RustTrafficHistorySourceHostTest {
    private val wall = 1_800_000_000_000L
    private val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 1), UUID(0, 2), 1L)
    private val selected = TrafficHistoryScope(scope.engine, scope.profileId)
    private val view = UUID(0, 3)
    private class Blobs : TrafficHistoryBlobs {
        val data = HashMap<TrafficHistoryScope, ByteArray>()
        var writes = 0
        var failAfter = false
        override fun read(scope: TrafficHistoryScope) = data[scope]?.copyOf()
        override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) {
            data[scope] = bytes.copyOf(); writes++
            if (failAfter) throw IOException("synthetic uncertain write")
        }
    }
    private class Fixture {
        val blobs = Blobs()
        val authority = TrafficHistoryCoordinator(TrafficHistoryStore(blobs))
        val source = RustTrafficHistorySource()
    }
    private fun document(up: Long, down: Long, node: String = "Verified node") = buildJsonObject {
        put("uploadTotal", 999999L); put("downloadTotal", 123456L); put("memory", 0L)
        putJsonArray("connections") {
            addJsonObject {
                put("id", UUID(0, 100).toString()); put("upload", up); put("download", down)
                putJsonArray("chains") { add(node); add("selector") }
                putJsonObject("metadata") {
                    put("type", "Inner"); put("host", "private.sub.fixture.test")
                    put("dnsMode", "normal"); put("process", "com.example.fixture"); put("uid", 10001)
                    put("sourceIP", "192.0.2.99"); put("inboundUser", "fixture-secret")
                }
            }
        }
    }
    private fun permit(f: Fixture, at: Long): TrafficHistoryCoordinator.Permit? {
        assertTrue(f.authority.open(view, selected, at))
        return f.authority.preflight(view, selected, scope, "UTC", wall + at, at, at * 1_000_000)
    }
    private fun capture(f: Fixture, p: TrafficHistoryCoordinator.Permit, at: Long, up: Long, down: Long,
                        node: String = "Verified node"): RustTrafficHistorySource.Capture {
        val c = f.source.begin(p, { scope }, {
            f.authority.currentDataEpoch(p, selected, scope, at)
        }, {
            RustTrafficCaptureRequest.CaptureClock(wall + at, at * 1_000_000)
        }, { app, uid -> app == "com.example.fixture" && uid == 10001 },
            { host -> "fixture.test".takeIf { host == "private.sub.fixture.test" } },
            { name -> name == node }, {})!!
        // Equivalent strict synthetic response already received by the existing
        // core rank path. The previous controller tests verify the actual one-GET
        // reuse; this fixture tests the service mapping and storage receipt.
        val token = c.request.receipt(scope.profileId.toString(), scope.generation)!!
        c.request.observe(document(up, down, node), token) {}
        return c
    }
    private fun mapped(f: Fixture, c: RustTrafficHistorySource.Capture) =
        f.source.receipt(c, scope, c.permit.lease.dataEpoch)!!
    private fun apply(f: Fixture, c: RustTrafficHistorySource.Capture, at: Long,
                      receipt: TrafficHistoryCoordinator.SourceReceipt = mapped(f, c)) =
        f.authority.complete(c.permit, selected, scope, receipt, wall + at, at) { scope }
    private fun ledger(f: Fixture, at: Long) =
        (f.authority.readAll(selected, selected, wall + at) as TrafficHistoryRead.Available).ledger
    private fun totals(f: Fixture, at: Long) = ledger(f, at).periods.getValue(TrafficHistoryPeriod.TODAY)

    @Test fun actualWindowConservesAllAxesAndDurableRetryOnlyConfirmsExactPending() {
        val f = Fixture()
        val a = capture(f, permit(f, 0)!!, 0, 100L, 200L)
        val baseline = mapped(f, a)
        assertTrue(baseline.batch.entries.isEmpty())
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, apply(f, a, 0, baseline))
        assertNull(permit(f, 29_999))
        val b = capture(f, permit(f, 30_000)!!, 30_000, 130L, 220L)
        val r = mapped(f, b)
        assertSame(r, mapped(f, b))
        assertEquals(setOf("com.example.fixture", "fixture.test", "Verified node"), r.batch.entries.map { it.label }.toSet())
        assertTrue(r.batch.entries.all { it.upload == 30L && it.download == 20L })
        assertFalse(r.batch.toString().contains("fixture"))
        assertFalse(r.confirm(scope.copy(generation = 99), r.batch.dataEpoch, r.batch.sequence))
        assertFalse(r.confirm(scope, UUID(0, 49), r.batch.sequence))
        assertFalse(r.confirm(scope, r.batch.dataEpoch, r.batch.sequence + 1))
        f.blobs.failAfter = true
        assertEquals(TrafficHistoryCoordinator.Outcome.RETRY_EXACT, apply(f, b, 30_000, r))
        assertNull(permit(f, 30_001))
        assertSame(r, mapped(f, b))
        f.blobs.failAfter = false
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED,
            f.authority.retry(view, selected, scope, wall + 30_002, 30_002) { scope })
        assertEquals(2, f.blobs.writes) // baseline and actual bytes; retry didn't add
        assertEquals(30L, totals(f, 30_002).upload)
        assertEquals(20L, totals(f, 30_002).download)
        assertNull(f.source.receipt(b, scope, b.permit.lease.dataEpoch))
        assertFalse(r.confirm(scope, r.batch.dataEpoch, r.batch.sequence))
        val c = capture(f, permit(f, 60_000)!!, 60_000, 135L, 224L)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, apply(f, c, 60_000))
        assertEquals(35L, totals(f, 60_000).upload)
        assertEquals(24L, totals(f, 60_000).download)
    }

    @Test fun clearRotatesEpochOldMappedReceiptRejectedAndFreshWindowBaselines() {
        val f = Fixture()
        val initial = capture(f, permit(f, 0)!!, 0, 10, 10)
        apply(f, initial, 0)
        val positive = capture(f, permit(f, 30_000)!!, 30_000, 20, 30)
        apply(f, positive, 30_000)
        val stale = capture(f, permit(f, 60_000)!!, 60_000, 200, 300)
        val staleReceipt = mapped(f, stale)
        val old = ledger(f, 60_000)
        val cleared = f.authority.clear(selected, selected, old.dataEpoch, old.revision, wall + 60_000)
            as TrafficHistoryClearResult.Cleared
        assertNotEquals(staleReceipt.batch.dataEpoch, cleared.ledger.dataEpoch)
        assertNull(f.source.receipt(stale, scope, cleared.ledger.dataEpoch))
        assertEquals(TrafficHistoryCoordinator.Outcome.STALE, apply(f, stale, 60_000, staleReceipt))
        f.source.retire(stale)
        val clean = capture(f, permit(f, 60_001)!!, 60_001, 200, 300)
        assertTrue(mapped(f, clean).batch.entries.isEmpty())
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, apply(f, clean, 60_001))
        assertEquals(0L, totals(f, 60_001).upload)
        assertEquals(0L, totals(f, 60_001).download)
        val fresh = capture(f, permit(f, 90_001)!!, 90_001, 203, 304)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, apply(f, fresh, 90_001))
        assertEquals(3L, totals(f, 90_001).upload)
        assertEquals(4L, totals(f, 90_001).download)
    }

    @Test fun verifiedButUnsafeLeafBecomesUnknownInsteadOfRejectingWholeBatch() {
        val f = Fixture()
        val label = " Verified node " // exact source label cannot be durable; never trim/remap it
        val initial = capture(f, permit(f, 0)!!, 0, 10, 10, label)
        apply(f, initial, 0)
        val positive = capture(f, permit(f, 30_000)!!, 30_000, 17, 18, label)
        val r = mapped(f, positive)
        val node = r.batch.entries.single { it.dimension == TrafficHistoryDimension.NODE }
        assertEquals("", node.label)
        assertEquals(7L, node.upload); assertEquals(8L, node.download)
        assertEquals(TrafficHistoryCoordinator.Outcome.CONFIRMED, apply(f, positive, 30_000, r))
        assertEquals(7L, totals(f, 30_000).upload)
        assertEquals(8L, totals(f, 30_000).download)
    }
}
