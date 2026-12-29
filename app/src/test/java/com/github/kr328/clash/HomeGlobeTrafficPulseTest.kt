package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeGlobeTrafficPulse
import org.junit.Assert.*
import org.junit.Test

class HomeGlobeTrafficPulseTest {
    private fun c(up: Long, down: Long) = HomeGlobeTrafficPulse.Counters(up, down)
    @Test fun aggregateMovementRequiresAdjacentMonotonicSamples() {
        val pulse = HomeGlobeTrafficPulse()
        assertFalse(pulse.observe(c(10, 10), 100))
        assertTrue(pulse.observe(c(11, 10), 1100))
        assertFalse(pulse.observe(c(11, 10), 2100))
        assertTrue(pulse.observe(c(11, 11), 3100))
        assertFalse(pulse.observe(c(1, 12), 4100))
        assertTrue(pulse.observe(c(2, 12), 5100))
        assertFalse(pulse.observe(c(3, 12), 9000))
        assertFalse(pulse.observe(null, 10000))
        assertFalse(pulse.observe(c(900, 990), 11000))
        pulse.clear()
        assertFalse(pulse.observe(c(901, 990), 12000))
    }
    @Test fun invalidAndSameTimeSamplesDoNotAnimate() {
        val pulse = HomeGlobeTrafficPulse()
        assertFalse(pulse.observe(c(-1, 0), 1))
        assertFalse(pulse.observe(c(0, 0), 10))
        assertFalse(pulse.observe(c(1, 1), 10))
        assertFalse(pulse.observe(c(2, 2), 20)) // first sample after invalid timestamp
        assertFalse(pulse.observe(c(3, 3), 19)) // backwards: clear again
        assertFalse(pulse.observe(c(4, 4), 21)) // fresh baseline
        assertTrue(pulse.observe(c(5, 5), 22))
    }
}
