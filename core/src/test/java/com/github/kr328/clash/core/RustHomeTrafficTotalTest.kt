package com.github.kr328.clash.core

import org.junit.Assert.*
import org.junit.Test

class RustHomeTrafficTotalTest {
    @Test fun exactBothZeroAndSingleDirectionPackingReuseLegacyRepresentation() {
        assertEquals(0L, RustTraffic.checkedHomeTotal(0L to 0L))
        assertEquals(5L shl 32, RustTraffic.checkedHomeTotal(5L to 0L))
        assertEquals(9L, RustTraffic.checkedHomeTotal(0L to 9L))
        assertEquals(RustTraffic.pack(1_048_576L to 2_048L),
            RustTraffic.checkedHomeTotal(1_048_576L to 2_048L))
    }

    @Test fun reservedUnavailableWordCannotAriseFromValidCountersIncludingSaturation() {
        val mib = 1024L * 1024L
        val threshold = 1042L * mib
        val edges = listOf(0L, 1L, 1023L, 1024L, 1025L, mib - 1L, mib,
            mib + 1L, threshold - 1L, threshold, threshold + 1L, Long.MAX_VALUE)
        for (up in edges) for (down in edges) {
            val packed = RustTraffic.checkedHomeTotal(up to down)
            assertNotNull(packed)
            // Long.MIN_VALUE would require upload tag=2 with payload zero,
            // but tag 2 requires >1MiB and has scaled payload >=100.
            assertNotEquals(Long.MIN_VALUE, packed)
        }
        assertTrue(RustTraffic.checkedHomeTotal(mib + 1L to 0L)!! < 0L)
        assertEquals(0L, RustTraffic.checkedHomeTotal(0L to 0L))
    }

    @Test fun invalidNativeCounterDoesNotTurnIntoApparentlyMeasuredZero() {
        assertNull(RustTraffic.checkedHomeTotal(-1L to 5L))
        assertNull(RustTraffic.checkedHomeTotal(5L to -1L))
        assertNull(RustTraffic.checkedHomeTotal(Long.MIN_VALUE to 0L))
    }
}
