package com.github.kr328.clash.service

import java.io.IOException
import java.util.concurrent.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class RustCleanupPreservationTest {
    // Coroutine debug stack-trace recovery may copy an IOException thrown
    // across withContext, keeping the original as its direct cause. Assert
    // the exact originating failure, not identity of the optional copy.
    private fun assertCleanupFailure(expected: IOException, actual: Throwable?) {
        assertNotNull(actual)
        assertEquals(expected.javaClass, actual!!.javaClass)
        assertEquals(expected.message, actual.message)
        if (actual !== expected) {
            assertSame(expected, actual.cause)
            assertTrue(actual.stackTrace.any { it.className.startsWith("_COROUTINE.") })
        }
    }

    @Test fun primaryFailureCancellationAndFatalArePreserved() = runBlocking {
        for (primary in listOf(IllegalStateException("vpn:rust:runtime"),
            CancellationException("fixture"), AssertionError("fixture"))) {
            var recorded = 0
            var actual: Throwable? = null
            try {
                withTunLifetime(
                    close = { throw IOException("private-fixture") },
                    preservePrimary = true,
                    recordCleanupFailure = { recorded++ },
                ) { throw primary }
            } catch (e: Throwable) { actual = e }
            assertSame(primary, actual)
            assertEquals("vpn:rust:runtime", primary.suppressed.single().message)
            assertNull(primary.suppressed.single().cause)
            assertEquals(1, recorded)
        }
    }

    @Test fun noPrimaryCleanupFailureIsNotSwallowed() = runBlocking {
        val failure = IOException("fixture")
        var actual: Throwable? = null
        try { withTunLifetime(close = { throw failure }, preservePrimary = true) {} }
        catch (e: Throwable) { actual = e }
        assertCleanupFailure(failure, actual)
    }

    @Test fun goDefaultKeepsExistingCleanupBehavior() = runBlocking {
        val primary = IllegalStateException("fixture-primary")
        val cleanup = IOException("fixture-cleanup")
        var actual: Throwable? = null
        try { withTunLifetime(close = { throw cleanup }) { throw primary } }
        catch (e: Throwable) { actual = e }
        assertCleanupFailure(cleanup, actual)
        assertEquals(0, primary.suppressed.size)
    }

    @Test fun journalFailureCannotMaskOriginalPrimary() {
        val primary = IllegalStateException("subscription:rust:loader")
        cleanupPreservingRustPrimary(primary, true,
            record = { throw LinkageError("private-journal-fixture") },
            cleanup = { throw LinkageError("private-native-fixture") })
        assertEquals("vpn:rust:runtime", primary.suppressed.single().message)
        assertNull(primary.suppressed.single().cause)
    }
}
