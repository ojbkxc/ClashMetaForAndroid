package com.github.kr328.clash

import com.github.kr328.clash.core.model.ActiveConnectionPageWire
import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class ConnectionPageNavigationTest {
    private fun id(n: Int) = UUID(0, n.toLong()).toString()
    private fun page(offset: Int, next: Int?, size: Int, sample: String = id(3),
        generation: Long = 5L) = ActiveConnectionPageWire(
        status = ActiveConnectionPageWire.Status.AVAILABLE,
        sessionId = id(1), profileId = id(2), sampleId = sample, ownerEpoch = id(4), engine = "GO",
        generation = generation, sampledAtNanos = 100L, observedCount = 40, complete = true,
        offset = offset, nextOffset = next,
        rows = List(size) { ActiveConnectionPageWire.Row(id(100+offset+it),
            ActiveConnectionPageWire.FieldState.UNKNOWN,
            destinationState = ActiveConnectionPageWire.FieldState.UNKNOWN,
            ruleState = ActiveConnectionPageWire.FieldState.UNKNOWN,
            chainState = ActiveConnectionPageWire.FieldState.UNKNOWN,
            counterState = ActiveConnectionPageWire.FieldState.UNKNOWN,
            rateState = ActiveConnectionPageWire.RateState.UNKNOWN) })
    @Test fun cursorHistoryUsesActualOffsetsNotAssumedPageSize() {
        val nav = ConnectionPageNavigation()
        val first = page(0, 17, 17)
        assertTrue(nav.fresh(first,id(1),id(2)))
        assertTrue(nav.move(page(17, 38, 21), true))
        assertEquals(0, nav.previousOffset())
        assertTrue(nav.move(page(38, null, 2), true))
        assertEquals(17, nav.previousOffset())
        assertTrue(nav.move(page(17, 38, 21), false))
        assertTrue(nav.move(first, false))
        assertFalse(nav.hasPrevious)
    }
    @Test fun mismatchedScopeAndStaleReplyCannotChangePage() {
        val nav = ConnectionPageNavigation()
        val first = page(0, 17, 17)
        assertTrue(nav.fresh(first,id(1),id(2)))
        assertFalse(nav.move(page(17,38,21,sample=id(8)), true))
        assertFalse(nav.move(page(17,38,21,generation=6), true))
        assertFalse(nav.move(page(17,38,21).copy(engine="RUST"), true))
        assertFalse(nav.move(page(17,38,21).copy(ownerEpoch=id(6)), true))
        assertEquals(first, nav.current)
        nav.clear()
        assertNull(nav.current)
        assertFalse(nav.move(page(17,38,21), true))
    }
}
