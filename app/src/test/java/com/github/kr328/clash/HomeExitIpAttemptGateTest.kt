package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

class HomeExitIpAttemptGateTest {
    private fun attempt(node: String = "fixture", watch: Long = 1, generation: Long = 1,
                        session: Long = 7, network: Long = 8) =
        HomeIpAttempt(watch, ExitIpHomeScope("rust", "fixture-profile", "Rule", node, session, network), generation)

    @Test fun rotationAndCancellationKeepOneExternalAttemptPerScope() {
        val shared = HomeExitIpAttemptGate()
        val key = attempt()
        assertTrue(shared.commit(shared.reserve(0)!!, key, 0))
        val secondOwner = shared
        assertTrue(secondOwner.hasAttempted { it.sameRoute(1, 1, "fixture-profile", "Rule", "fixture") })
        assertNull(secondOwner.reserve(29_999))
        assertFalse(secondOwner.commit(secondOwner.reserve(30_000)!!, key, 30_000))
        val next = attempt(generation = 2)
        assertFalse(shared.hasAttempted { it == next })
        assertTrue(shared.commit(shared.reserve(60_000)!!, next, 60_000))
    }

    @Test fun preflightFailureAndSupersededTicketDoNotConsumePermanentSlot() {
        val gate = HomeExitIpAttemptGate()
        val key = attempt()
        val failed = gate.reserve(0)!!
        assertFalse(gate.hasAttempted { it == key })
        assertNull(gate.reserve(1000))
        val newer = gate.reserve(30_000)!!
        assertFalse(gate.commit(failed, key, 30_000))
        assertFalse(gate.hasAttempted { it == key })
        assertTrue(gate.commit(newer, key, 30_000))
        assertTrue(gate.hasAttempted { it == key })
    }

    @Test fun expiredTicketAndLateStartCannotBypassCooldown() {
        val gate = HomeExitIpAttemptGate()
        val key = attempt()
        val expired = gate.reserve(0)!!
        assertFalse(gate.commit(expired, key, 30_000))
        assertFalse(gate.hasAttempted { it == key })
        val valid = gate.reserve(30_000)!!
        assertTrue(gate.commit(valid, key, 59_999))
        assertNull(gate.reserve(89_998))
        val next = attempt(watch = 2)
        assertTrue(gate.commit(gate.reserve(89_999)!!, next, 89_999))
    }

    @Test fun boundedRetentionAndNonnegativeMonotonicClock() {
        val gate = HomeExitIpAttemptGate(limit = 2)
        val a = attempt("a")
        val b = attempt("b")
        val c = attempt("c")
        assertNull(gate.reserve(-1))
        assertTrue(gate.commit(gate.reserve(0)!!, a, 0))
        assertTrue(gate.commit(gate.reserve(30_000)!!, b, 30_000))
        assertNull(gate.reserve(29_999))
        assertTrue(gate.commit(gate.reserve(Long.MAX_VALUE)!!, c, Long.MAX_VALUE))
        assertNull(gate.reserve(Long.MAX_VALUE))
        assertFalse(gate.hasAttempted { it == a })
        assertTrue(gate.hasAttempted { it == b })
        assertTrue(gate.hasAttempted { it == c })
    }

    @Test fun retiringWatchRevokesPendingTicketWithoutResettingGlobalCooldown() {
        val gate = HomeExitIpAttemptGate()
        val old = attempt()
        val ticket = gate.reserve(0)!!
        gate.retireReservations()
        assertFalse(gate.commit(ticket, old, 1))
        assertNull(gate.reserve(29_999))
        val next = attempt(watch = 2)
        assertTrue(gate.commit(gate.reserve(30_000)!!, next, 30_000))
        gate.retireReservations()
        assertTrue(gate.hasAttempted { it == next })
        assertNull(gate.reserve(59_999))
    }

    @Test fun sameTicketConcurrentCommitStartsAtMostOneRealFetch() {
        val gate = HomeExitIpAttemptGate()
        val key = attempt()
        val ticket = gate.reserve(0)!!
        val start = CountDownLatch(1)
        val workers = Executors.newFixedThreadPool(2)
        try {
            val calls = (1..2).map { workers.submit<Boolean> { start.await(); gate.commit(ticket, key, 0) } }
            start.countDown()
            assertEquals(1, calls.count { it.get(2, TimeUnit.SECONDS) })
        } finally { workers.shutdownNow() }
    }
}
