package com.github.kr328.clash

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class ExitIpObservationTest {
    private data class Path(val engine: String, val profile: String, val mode: String,
                            val node: String, val generation: Int)
    private val initial = Path("go", "fixture", "rule", "one", 1)
    private val measured = ExitIpResult.parse("1.1.1.1", "US", 10)!!

    @Test fun neverRequestsWhenPathCannotBeProven() = runBlocking {
        var calls = 0
        assertNull(observeExitIp<Path>({ null }, { calls++; measured }))
        assertEquals(0, calls)
    }

    @Test fun returnsOnlyOneObservationForUnchangedPath() = runBlocking {
        var calls = 0
        assertEquals(measured, observeExitIp({ initial }, { calls++; measured }))
        assertEquals(1, calls)
    }

    @Test fun dropsStaleResultsForEveryScopeDimension() = runBlocking {
        for (next in listOf(null, initial.copy(engine = "rust"), initial.copy(profile = "other"),
                initial.copy(mode = "global"), initial.copy(node = "two"), initial.copy(generation = 2))) {
            var scope: Path? = initial
            assertNull(observeExitIp({ scope }, { scope = next; measured }))
        }
    }
}
