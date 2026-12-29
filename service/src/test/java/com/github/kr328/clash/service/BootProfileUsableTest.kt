package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class BootProfileUsableTest {
    @Test fun requiresInstalledConfigAndRejectsKnownExpiry() {
        assertFalse(bootProfileUsable(false, 0, 100))
        assertFalse(bootProfileUsable(true, -1, 100))
        assertFalse(bootProfileUsable(true, 99, 100))
        assertFalse(bootProfileUsable(true, 100, 100))
        assertTrue(bootProfileUsable(true, 101, 100))
        assertTrue(bootProfileUsable(true, 0, 100))
    }

    @Test fun transitionalOwnerBlocksSecondRestoreAndOnlyLiveOwnerInvalidatesIntent() {
        val gate = ServiceReadiness()
        val first = Any()
        val other = Any()
        var cleared = 0
        assertFalse(gate.hasOwner())
        assertTrue(gate.begin(first) {})
        assertTrue(gate.hasOwner())
        assertNull(gate.currentProfile())
        assertFalse(gate.begin(other) {})
        gate.loaded(first, "test") {}
        gate.invalidateProfile(other) { cleared++ }
        assertEquals(0, cleared)
        gate.invalidateProfile(first) { cleared++ }
        assertEquals(1, cleared)
        assertTrue(gate.hasOwner())
        gate.quiesce(first)
        assertTrue(gate.hasOwner())
        gate.end(first) {}
        assertFalse(gate.hasOwner())
    }
}
