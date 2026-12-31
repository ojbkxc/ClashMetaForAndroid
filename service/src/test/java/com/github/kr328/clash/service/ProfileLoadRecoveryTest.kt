package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.module.ConfigurationModule.LoadException
import java.util.UUID
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.junit.Assert.*
import org.junit.Test

class ProfileLoadRecoveryTest {
    @Test fun newerChoiceQueuedBehindFailedLoadWinsBeforeRuntimeStopDecision() = runBlocking {
        val old = UUID.randomUUID()
        val latest = UUID.randomUUID()
        var selected = old
        val lock = Mutex()
        val entered = CompletableDeferred<Unit>()
        val release = CompletableDeferred<Unit>()
        val decision = CompletableDeferred<Boolean>()
        val failure = LoadException("fixed error", old, true)

        val loading = launch {
            lock.withLock {
                entered.complete(Unit)
                release.await()
            }
            decision.complete(failure.stopDecision.await())
        }
        entered.await()
        // Queue the newer selection before delivering the failed attempt to
        // the runtime, matching ProfileProcessor.edit's ownership ordering.
        val change = launch(start = CoroutineStart.UNDISPATCHED) {
            lock.withLock { selected = latest }
        }
        val runtime = launch(start = CoroutineStart.UNDISPATCHED) {
            lock.withLock {
                assertFalse(failure.resolve(selected) { fail("stale failure stopped VPN") })
            }
        }
        release.complete(Unit)
        change.join()
        runtime.join()
        loading.join()
        assertFalse(decision.await())
        assertEquals(latest, selected)
    }

    @Test fun currentOrUnknownFailureStopsWithoutRetryOrFallback() = runBlocking {
        val selected = UUID.randomUUID()
        val current = LoadException("fixed error", selected, true)
        var terminal = 0
        assertTrue(current.resolve(selected) { terminal++ })
        assertTrue(current.stopDecision.await())
        val missing = LoadException("fixed error", null, true)
        assertTrue(missing.resolve(null) { terminal++ })
        val unknown = LoadException("fixed error", null, false)
        assertTrue(unknown.resolve(selected) { terminal++ })
        assertEquals(3, terminal)
    }

    @Test fun knownPriorProfileWithUnconfirmedNativeCleanupCannotRestartLatestChoice() = runBlocking {
        val old = UUID.randomUUID()
        val latest = UUID.randomUUID()
        val failure = LoadException("vpn:rust:runtime", old, false)
        var stopped = 0
        assertTrue(failure.resolve(latest) { stopped++ })
        assertTrue(failure.stopDecision.await())
        assertEquals(1, stopped)
    }

    @Test fun cancellationWhileWaitingForRuntimeDoesNotRetryOrPublishReady() = runBlocking {
        val failure = LoadException("fixed error", UUID.randomUUID(), true)
        var continued = false
        val waiting = launch(start = CoroutineStart.UNDISPATCHED) {
            failure.stopDecision.await()
            continued = true
        }
        waiting.cancelAndJoin()
        assertFalse(continued)
        assertFalse(failure.stopDecision.isCompleted)
    }

    @Test fun uncertainReadinessCanRecoverButRevokedOrStaleOwnersCannotPublish() {
        val gate = ServiceReadiness()
        val old = Any()
        val successor = Any()
        gate.begin(old) {}
        gate.loaded(old, "previous") {}
        gate.invalidateProfile(old)
        assertNull(gate.readySession())
        gate.loaded(old, "latest") { assertTrue(it) }
        assertEquals("latest", gate.currentProfile())

        gate.invalidateProfile(old)
        gate.quiesce(old)
        gate.loaded(old, "late") { fail("revoked owner published readiness") }
        assertNull(gate.readySession())
        gate.end(old) {}
        gate.begin(successor) {}
        gate.loaded(successor, "new session") {}
        gate.invalidateProfile(old)
        assertSame(successor, gate.readySession()?.first)
        assertEquals("new session", gate.currentProfile())
    }
}
