package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.core.rust.RustTrafficCaptureRequest
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test

class RustTrafficHistorySourceTest {
    private val wall = 1_800_000_000_000L
    private val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 1), UUID(0, 2), 1L)
    private val selected = TrafficHistoryScope(scope.engine, scope.profileId)
    private val view = UUID(0, 3)
    private class Blobs : TrafficHistoryBlobs {
        override fun read(scope: TrafficHistoryScope): ByteArray? = null
        override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) = error("must not persist without actual source receipt")
    }
    private val authority = TrafficHistoryCoordinator(TrafficHistoryStore(Blobs()))
    private val source = RustTrafficHistorySource()

    private fun permit(now: Long = 0): TrafficHistoryCoordinator.Permit {
        assertTrue(authority.open(view, selected, now))
        return authority.preflight(view, selected, scope, "UTC", wall + now, now, now * 1_000_000)!!
    }
    private fun begin(p: TrafficHistoryCoordinator.Permit, now: Long = 0,
                      actual: ConnectionScope? = scope, epoch: UUID? = p.lease.dataEpoch) =
        source.begin(p, { actual }, {
            authority.currentDataEpoch(p, selected, actual, now)?.takeIf { it == epoch }
        }, {
            RustTrafficCaptureRequest.CaptureClock(wall + now, now * 1_000_000)
        }, { _, _ -> false }, { null }, { false }, {})

    @Test fun onlyExactRustAuthorityPermitCanOpenSingleSourceAndNoRawCaptureMeansNoReceipt() {
        val p = permit()
        assertNull(begin(p, actual = scope.copy(engine = ConnectionEngine.GO)))
        assertNull(begin(p, actual = scope.copy(generation = 2)))
        assertNull(begin(p, epoch = UUID(0, 9)))
        val captured = begin(p)!!
        assertNull(begin(p))
        assertNull(source.receipt(captured, scope, p.lease.dataEpoch))
        assertNull(source.receipt(captured, scope, null))
        authority.cancel(p)
        source.retire(captured)
        assertNull(begin(p))
    }

    @Test fun supersededLeaseAndLateRetireCannotChangeNewCapture() {
        val p = permit()
        val old = begin(p)!!
        authority.close(view)
        val nextPermit = permit(1)
        assertNotSame(p.lease, nextPermit.lease)
        val current = begin(nextPermit, 1)!!
        assertNull(source.receipt(old, scope, nextPermit.lease.dataEpoch))
        source.retire(old)
        assertNull(begin(nextPermit, 1)) // new capture still occupies that lease
        assertNull(source.receipt(current, scope, nextPermit.lease.dataEpoch))
        authority.cancel(nextPermit)
        source.retire(current)
        assertNull(begin(nextPermit, 1))
    }
}
