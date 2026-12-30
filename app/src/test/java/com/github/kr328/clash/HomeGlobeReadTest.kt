package com.github.kr328.clash

import com.github.kr328.clash.service.remote.HomeRegionRead.BUSY
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HomeGlobeReadTest {
    @Test fun waitsOnlyForBusyProfileAndStopsOnSuccess() = runBlocking {
        val pauses = mutableListOf<Long>()
        var calls = 0
        val result = readHomeGlobe({ true }, { pauses.add(it) }) {
            if (++calls < 4) BUSY else "[]"
        }
        assertEquals("[]", result)
        assertEquals(listOf(250L, 500L, 1000L), pauses)
    }

    @Test fun cancellationAndBusyBudgetDoNotLeakAttempts() = runBlocking {
        var current = true
        var calls = 0
        assertNull(readHomeGlobe({ current }, { current = false }) { calls++; BUSY })
        assertEquals(1, calls)
        calls = 0
        assertNull(readHomeGlobe({ true }, {}) { calls++; BUSY })
        assertEquals(5, calls)
        calls = 0
        assertNull(readHomeGlobe({ true }, {}) { calls++; null })
        assertEquals(2, calls)
    }

    @Test fun staleOrRejectedReadsNeverRetry() = runBlocking {
        var current = true
        assertNull(readHomeGlobe({ current }, { error("unexpected delay") }) {
            current = false
            "[]"
        })
        assertEquals("", readHomeGlobe({ true }, { error("unexpected delay") }) { "" })
    }
}
