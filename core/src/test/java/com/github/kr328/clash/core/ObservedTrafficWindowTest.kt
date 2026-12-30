package com.github.kr328.clash.core

import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test

class ObservedTrafficWindowTest {
    private val window = ObservedTrafficWindow()
    private fun flow(id: Long, up: Long, down: Long, site: String = "a.test") =
        ObservedTrafficWindow.Flow(UUID(0, id), "com.example", site, "leaf", up, down)

    @Test fun deltasNeverDoubleCountAndSessionChangesDiscardAllPreviousRows() {
        fun snapshot(vararg rows: ObservedTrafficWindow.Flow, profile: String = "a", gen: Long = 1L) =
            window.observe(profile, gen, rows.toList(), true, null)
        val opened = snapshot(flow(1, 10, 12), flow(2, 5, 23))
        assertEquals(50L, opened.applications.single().bytes)
        assertEquals(opened, snapshot(flow(1, 10, 12), flow(2, 5, 23)))
        assertEquals(opened, snapshot())
        val reset = snapshot(flow(1, 12, 3))
        assertFalse(reset.complete)
        assertEquals(52L, reset.nodes.single().bytes)
        assertEquals(54L, snapshot(flow(1, 12, 14)).websites.single().bytes)
        assertTrue(snapshot(gen = 2).applications.isEmpty())
        assertEquals(1L, snapshot(flow(1, 0, 1), gen = 2).nodes.single().bytes)
        assertTrue(snapshot(profile = "b", gen = 2).websites.isEmpty())
    }

    @Test fun aggregateBeforeRankingAndBoundNewNamesWithoutDroppingBytes() {
        val many = List(2300) { flow(it.toLong(), 1, 0, "s$it.test") }
        val snapshot = window.observe("p", 1, many, true, null)
        assertEquals(20, snapshot.websites.size)
        assertFalse(snapshot.complete)
        assertEquals(2300L, snapshot.applications.single().upload)
        val biggest = window.observe("p", 1, listOf(flow(2000, 900, 0, "s2000.test")), true, null)
        assertEquals("s2000.test", biggest.websites.first().name)
        assertEquals(900L, biggest.websites.first().upload)
        assertEquals(3199L, biggest.applications.single().upload)
    }

    @Test fun nodeTotalsNeverMixWithSampledBytes() {
        val sample = listOf(flow(1, 50, 50))
        val fallback = window.observe("p", 1, sample, true, null)
        assertEquals(100L, fallback.nodes.single().bytes)
        assertFalse(fallback.sessionNodes)
        val native = listOf(ActiveTrafficRankRow("real", 200, 1))
        val result = window.observe("p", 1, sample, true, native)
        assertEquals(native, result.nodes)
        assertTrue(result.sessionNodes)
        assertTrue(result.sampled)
        val stale = window.observe("p", 1, emptyList(), true, null)
        assertFalse(stale.complete)
        assertEquals(native, stale.nodes)
        assertEquals(result, window.observe("p", 1, emptyList(), true, native))
    }
}
