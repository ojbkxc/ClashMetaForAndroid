package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.launchOwnedRuntime
import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.coroutines.CoroutineContext

class RuntimeTerminationTest {
    private class QueuedDispatcher : CoroutineDispatcher() {
        private val tasks = ConcurrentLinkedQueue<Runnable>()
        override fun dispatch(context: CoroutineContext, block: Runnable) {
            tasks.add(block)
        }

        fun drain() {
            while (true) (tasks.poll() ?: return).run()
        }
    }

    @Test fun cancellationBeforeFirstDispatchStillRetiresTheForegroundOwner() {
        val owner = Any()
        val readiness = ServiceReadiness()
        readiness.begin(owner) {}
        val dispatcher = QueuedDispatcher()
        val parent = Job()
        val scope = CoroutineScope(parent)
        var ran = false
        var stops = 0
        val runtime = scope.launchOwnedRuntime(dispatcher, { failure ->
            assertNull(failure)
            if (readiness.quiesce(owner)) {
                ++stops
            }
        }) { ran = true }

        runtime.cancel()
        dispatcher.drain()
        assertTrue(runtime.isCancelled)
        assertFalse(ran)
        assertEquals(1, stops)
        readiness.loaded(owner, "late") { fail("cancelled runtime became ready") }
        assertNull(readiness.readySession())
        assertTrue(parent.isActive)
        parent.cancel()
    }

    @Test fun initializationFailureReportsAfterCleanupAndDoesNotCancelServiceScope() = runBlocking {
        val parent = Job()
        val scope = CoroutineScope(parent)
        val result = CompletableDeferred<Exception?>()
        val failure = IllegalStateException("fixture initialization failed")
        var cleanup = false
        val runtime = scope.launchOwnedRuntime(Dispatchers.Default, {
            assertTrue(cleanup)
            result.complete(it)
        }) {
            try {
                throw failure
            } finally {
                cleanup = true
            }
        }
        assertSame(failure, withTimeout(5000) { result.await() })
        runtime.join()
        assertTrue(parent.isActive)
        parent.cancel()
    }

    @Test fun childFailureReportsOnlyAfterSiblingFinalizers() = runBlocking {
        val parent = Job()
        val scope = CoroutineScope(parent)
        val result = CompletableDeferred<Exception?>()
        val failure = IllegalStateException("fixture module failed")
        val entered = CompletableDeferred<Unit>()
        val siblingStopped = CompletableDeferred<Unit>()
        val runtime = scope.launchOwnedRuntime(Dispatchers.Default, {
            assertTrue(siblingStopped.isCompleted)
            result.complete(it)
        }) {
            coroutineScope {
                launch {
                    try {
                        entered.complete(Unit)
                        awaitCancellation()
                    } finally {
                        siblingStopped.complete(Unit)
                    }
                }
                entered.await()
                launch { throw failure }
            }
        }
        // With JVM assertions/debug enabled, coroutines may recover a
        // stacktrace by copying the exception and keeping its original cause.
        // Verify the original error identity, type and message in either form.
        val reported = withTimeout(5000) { result.await() }
        assertTrue(reported === failure || reported?.cause === failure)
        assertEquals(failure.javaClass, reported?.javaClass)
        assertEquals(failure.message, reported?.message)
        runtime.join()
        assertTrue(parent.isActive)
        parent.cancel()
    }

    @Test fun lateCompletionCannotStopReplacementOwner() {
        val readiness = ServiceReadiness()
        val old = Any()
        val replacement = Any()
        readiness.begin(old) {}
        readiness.loaded(old, "old") {}
        val dispatcher = QueuedDispatcher()
        val parent = Job()
        val scope = CoroutineScope(parent)
        var stops = 0
        val runtime = scope.launchOwnedRuntime(dispatcher, {
            if (readiness.quiesce(old)) ++stops
        }) { throw IllegalStateException("old runtime failed") }

        readiness.end(old) {}
        readiness.begin(replacement) {}
        readiness.loaded(replacement, "new") {}
        dispatcher.drain()
        assertTrue(runtime.isCompleted)
        assertEquals(0, stops)
        assertSame(replacement, readiness.readySession()?.first)
        assertEquals("new", readiness.currentProfile())
        parent.cancel()
    }
}
