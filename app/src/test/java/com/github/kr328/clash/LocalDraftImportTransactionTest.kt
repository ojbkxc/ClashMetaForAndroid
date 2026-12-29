package com.github.kr328.clash

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class LocalDraftImportTransactionTest {
    private class Fake {
        var current = true
        var pending = false
        var installed = false
        val events = mutableListOf<String>()
        val original = byteArrayOf(1,2,3)

        suspend fun run(fail: String? = null, stale: Boolean = false, cancelWrite: Boolean = false): String =
            LocalDraftImportTransaction.run(
                current = { current },
                create = { events += "create"; pending = true; "new" },
                write = { id ->
                    assertEquals("new",id); events += "write"
                    if (cancelWrite) currentCoroutineContext().cancel()
                    if (stale) current = false
                    if (fail == "write") error("fixture write")
                },
                commit = { id ->
                    assertEquals("new",id); events += "validate/commit"
                    if (fail == "commit") error("fixture validation")
                    pending = false; installed = true
                },
                readBack = { id ->
                    assertEquals("new",id); events += "readback"
                    if (fail == "receipt") null else "Shared node"
                },
                release = { id -> assertEquals("new",id); events += "release"; pending = false },
            )
    }

    @Test fun newDraftOnlySuccessfulReadbackAndRelease() = runBlocking {
        val f = Fake()
        assertEquals("Shared node",f.run())
        assertEquals(listOf("create","write","validate/commit","readback","release"),f.events)
        assertTrue(f.installed)
        assertFalse(f.pending)
        assertArrayEquals(byteArrayOf(1,2,3),f.original)
    }

    @Test fun writeAndValidationFailureReleaseDraftWithoutChangingExisting() = runBlocking {
        for (failure in listOf("write","commit")) {
            val f = Fake()
            assertTrue(runCatching { f.run(failure) }.isFailure)
            assertEquals("release",f.events.last())
            assertFalse(f.installed)
            assertFalse(f.pending)
            assertFalse("readback" in f.events)
            assertArrayEquals(byteArrayOf(1,2,3),f.original)
        }
    }

    @Test fun missingReadbackIsNotSuccessAndCannotDeleteCommittedProfile() = runBlocking {
        val f = Fake()
        assertTrue(runCatching { f.run("receipt") }.isFailure)
        assertTrue(f.installed)
        assertFalse(f.pending)
        assertEquals("release",f.events.last())
        assertArrayEquals(byteArrayOf(1,2,3),f.original)
    }

    @Test fun ownerChangeAndCancellationDoNotCommitOrUseAnotherManager() = runBlocking {
        val stale = Fake()
        assertTrue(runCatching { stale.run(stale = true) }.isFailure)
        assertEquals(listOf("create","write"),stale.events)
        val cancelled = Fake()
        launch { cancelled.run(cancelWrite = true) }.join()
        assertEquals(listOf("create","write","release"),cancelled.events)
        assertFalse(cancelled.pending)
        assertFalse(cancelled.installed)
        assertArrayEquals(byteArrayOf(1,2,3),cancelled.original)
    }

    @Test fun cancelledWhileCreateReceiptInFlightReleasesExactNewDraftWithoutWriting() = runBlocking {
        val allocated = CompletableDeferred<Unit>()
        val deliverReceipt = CompletableDeferred<Unit>()
        val events = mutableListOf<String>()
        var pending = false
        val job = launch {
            LocalDraftImportTransaction.run(
                current = { true },
                create = {
                    events += "create"
                    pending = true // remote DB already allocated UUID
                    allocated.complete(Unit)
                    deliverReceipt.await() // Binder reply still in flight
                    "allocated-uuid"
                },
                write = { events += "credential write" },
                commit = { events += "commit" },
                readBack = { "never" },
                release = { id ->
                    assertEquals("allocated-uuid",id)
                    events += "release"
                    pending = false
                }
            )
        }
        allocated.await()
        job.cancel()
        deliverReceipt.complete(Unit)
        job.join()
        assertEquals(listOf("create","release"),events)
        assertFalse(pending)
    }

    @Test fun alreadyCancelledCallerNeverCreatesDraft() = runBlocking {
        val f = Fake()
        launch {
            currentCoroutineContext().cancel()
            f.run()
        }.join()
        assertTrue(f.events.isEmpty())
        assertFalse(f.pending)
        assertFalse(f.installed)
    }

    @Test fun retiredManagerDuringCreateNeverWritesOrReleasesThroughNewOwner() = runBlocking {
        val allocated = CompletableDeferred<Unit>()
        val deliverReceipt = CompletableDeferred<Unit>()
        val events = mutableListOf<String>()
        var originalCurrent = true
        val job = launch {
            LocalDraftImportTransaction.run(
                current = { originalCurrent },
                create = {
                    events += "create"
                    allocated.complete(Unit)
                    deliverReceipt.await()
                    "retired-exact-uuid"
                },
                write = { events += "credential write" },
                commit = { events += "commit" },
                readBack = { "never" },
                release = { events += "release via replaced manager" }
            )
        }
        allocated.await()
        originalCurrent = false
        job.cancel()
        deliverReceipt.complete(Unit)
        job.join()
        assertEquals(listOf("create"),events)
    }

    @Test fun createFailureWithoutReceiptCannotGuessWhatToRelease() = runBlocking {
        val events = mutableListOf<String>()
        val result = runCatching {
            LocalDraftImportTransaction.run<String>(
                current = { true },
                create = { events += "create"; error("synthetic unavailable receipt") },
                write = { events += "credential write" },
                commit = { events += "commit" },
                readBack = { "never" },
                release = { events += "release guessed ID" }
            )
        }
        assertTrue(result.isFailure)
        assertEquals(listOf("create"),events)
    }
}
