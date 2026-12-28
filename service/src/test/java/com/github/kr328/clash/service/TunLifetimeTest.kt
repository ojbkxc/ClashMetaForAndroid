package com.github.kr328.clash.service

import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test

class TunLifetimeTest {
    @Test fun cancellationBeforeChildDispatchStillClosesParentOwnedResources() = runBlocking {
        val acquired = CompletableDeferred<Unit>()
        val closed = CompletableDeferred<Unit>()
        var childRan = false
        var closes = 0
        val owner = launch {
            withTunLifetime(close = {
                closes++
                closed.complete(Unit)
            }) {
                // Model an asynchronously created module which never ran, even
                // though its parent already synchronously attached the TUN.
                val child = launch(start = CoroutineStart.LAZY) { childRan = true }
                acquired.complete(Unit)
                child.cancel()
                awaitCancellation()
            }
        }
        acquired.await()
        owner.cancelAndJoin()
        assertTrue(closed.isCompleted)
        assertFalse(childRan)
        assertEquals(1, closes)
    }

    @Test fun setupFailureStillClosesPartialResourcesAndPropagatesFailure() = runBlocking {
        var closed = false
        val failure = IllegalStateException("establish rejected")
        try {
            withTunLifetime(close = { closed = true }) { throw failure }
        } catch (actual: IllegalStateException) {
            assertSame(failure, actual)
        }
        assertTrue(closed)
    }

    @Test fun revocationQuiescesCurrentOwnerAndCannotClearSuccessorRestartPreference() {
        val gate = ServiceReadiness()
        val old = Any()
        val replacement = Any()
        var restart = false
        gate.begin(old) { restart = true }
        gate.loaded(old, "old") {}
        gate.quiesce(old) { restart = false }
        assertFalse(restart)
        assertNull(gate.readySession())
        gate.loaded(old, "late") { fail("revoked VPN announced ready") }
        gate.end(old) {}
        gate.begin(replacement) { restart = true }
        gate.loaded(replacement, "new") {}
        gate.quiesce(old) { restart = false }
        assertTrue(restart)
        assertSame(replacement, gate.readySession()?.first)
    }
}
