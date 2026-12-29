package com.github.kr328.clash

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Exercise the actual compare-and-mutate helper shared by both login paths. */
class PanelSessionOwnershipConcurrencyTest {
    private data class State(val account: String, val revision: Long)
    private class Fixture {
        val monitor = Any()
        var state = State("", 0)
        var allowed = true
        var writes = 0

        fun mutate(expected: State, account: String): State? = withExpectedPanelState(
            monitor = monitor,
            expected = expected,
            read = { state },
            eligible = { allowed },
            mutate = {
                // Readback and mutation must share the same synchronized boundary.
                assertTrue(Thread.holdsLock(monitor))
                writes++
                State(account, state.revision + 1).also { state = it }
            },
        )
    }

    @Test fun delayedNativeCannotReplaceNewModernLoginEvenIfSameAccount() {
        val fixture = Fixture()
        val nativeExpected = fixture.state
        assertEquals(State("account", 1), fixture.mutate(nativeExpected, "account"))
        assertNull(fixture.mutate(nativeExpected, "account"))
        assertEquals(1, fixture.writes)
        assertEquals(State("account", 1), fixture.state)
    }

    @Test fun delayedModernCannotReplaceNewNativeLoginOrClearItsSession() {
        val fixture = Fixture()
        val modernExpected = fixture.state
        val nativeSession = fixture.mutate(modernExpected, "native")
        assertEquals(State("native", 1), nativeSession)
        assertNull(fixture.mutate(modernExpected, "web"))
        assertNull(fixture.mutate(modernExpected, "")) // stale sign-out
        assertEquals(nativeSession, fixture.state)
        assertEquals(1, fixture.writes)
    }

    @Test fun cancelledAndStoppedAttemptsNeverMutateCurrentIdentity() {
        val fixture = Fixture()
        val expected = fixture.state
        fixture.allowed = false
        assertNull(fixture.mutate(expected, "cancelled"))
        assertFalse(fixture.allowed)
        assertEquals(expected, fixture.state)
        assertEquals(0, fixture.writes)
    }

    @Test fun concurrentCandidatesWithSameRevisionCannotBothWin() {
        val fixture = Fixture()
        val expected = fixture.state
        val ready = CountDownLatch(2)
        val start = CountDownLatch(1)
        val executor = Executors.newFixedThreadPool(2)
        try {
            val futures = listOf("native", "web").map { account ->
                executor.submit<State?> {
                    ready.countDown()
                    check(start.await(5, TimeUnit.SECONDS))
                    fixture.mutate(expected, account)
                }
            }
            assertTrue(ready.await(5, TimeUnit.SECONDS))
            start.countDown()
            val results = futures.map { it.get(5, TimeUnit.SECONDS) }
            assertEquals(1, results.count { it != null })
            assertEquals(1, fixture.writes)
            assertEquals(1L, fixture.state.revision)
            assertTrue(fixture.state.account in listOf("native", "web"))
        } finally {
            start.countDown()
            executor.shutdownNow()
        }
    }
}
