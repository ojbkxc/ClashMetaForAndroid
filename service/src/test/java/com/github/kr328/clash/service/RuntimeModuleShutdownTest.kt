package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.stopRuntimeModules
import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Test

class RuntimeModuleShutdownTest {
    @Test fun everyChildFinishesBeforeRuntimeCanReset() = runBlocking {
        val entered = CompletableDeferred<Unit>()
        val cleanupEntered = CompletableDeferred<Unit>()
        val releaseCleanup = CompletableDeferred<Unit>()
        val module = launch {
            try {
                entered.complete(Unit)
                awaitCancellation()
            } finally {
                withContext(NonCancellable) {
                    cleanupEntered.complete(Unit)
                    releaseCleanup.await()
                }
            }
        }
        entered.await()
        var reset = false
        val teardown = launch {
            stopRuntimeModules(listOf(module))
            reset = true
        }
        cleanupEntered.await()
        assertFalse(reset)
        releaseCleanup.complete(Unit)
        teardown.join()
        assertTrue(module.isCompleted)
        assertTrue(reset)
    }
}
