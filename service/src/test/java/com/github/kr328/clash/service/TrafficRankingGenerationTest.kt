package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class TrafficRankingGenerationTest {
    @Test fun oldSessionResponseNeverMatchesUpdatedOrReplacementProfile() {
        val gate = ServiceReadiness()
        val first = Any()
        val second = Any()
        gate.begin(first) {}
        assertNull(gate.readySnapshot())
        gate.loaded(first,"same") {}
        val before = gate.readySnapshot()!!.generation
        gate.loaded(first,"same") {}
        val reloaded = gate.readySnapshot()!!.generation
        assertTrue(reloaded > before)
        gate.invalidateProfile(first)
        assertNull(gate.readySnapshot())
        gate.quiesce(first)
        gate.loaded(first,"late") {}
        assertNull(gate.readySnapshot())
        gate.end(first) {}
        gate.begin(second) {}
        gate.loaded(second,"same") {}
        assertTrue(gate.readySnapshot()!!.generation > reloaded)
        gate.loaded(first,"late") {}
        assertSame(second, gate.readySnapshot()!!.owner)
    }
}
