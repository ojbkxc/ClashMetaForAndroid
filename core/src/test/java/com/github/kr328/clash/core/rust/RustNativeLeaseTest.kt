package com.github.kr328.clash.core.rust

import java.io.Closeable
import java.io.IOException
import java.util.concurrent.CancellationException
import org.junit.Assert.*
import org.junit.Test

class RustNativeLeaseTest {
    private class Fd(private val closed: () -> Unit) : Closeable {
        override fun close() = closed()
    }

    @Test fun duplicateFailureDoesNotCloseBorrowedOrInventOwnedFd() {
        val lease = RustNativeLease<Fd>()
        var nativeStops = 0
        var attached = 0
        lease.beginNative()
        assertThrows(IOException::class.java) { lease.attach({ throw IOException("synthetic") }) { attached++ } }
        assertNull(lease.ownedTun)
        assertEquals(0, attached)
        assertTrue(lease.ownsNative)
        lease.stop { nativeStops++ }
        assertEquals(1, nativeStops)
        assertFalse(lease.ownsNative)
    }

    @Test fun failedAttachStopsNativeBeforeOwnedDupAndPreservesPrimary() {
        val lease = RustNativeLease<Fd>()
        val order = mutableListOf<String>()
        var borrowedCloses = 0
        val borrowed = Fd { borrowedCloses++ }
        val reason = IllegalStateException("vpn:rust:runtime")
        lease.beginNative()
        val actual = assertThrows(IllegalStateException::class.java) {
            try { lease.attach({ Fd { order += "dup-close" } }) { throw reason } }
            catch (e: Exception) { failAfterRustCleanup(e) { lease.stop { order += "stop"; throw UnsatisfiedLinkError("private-fixture") } } }
        }
        assertSame(reason, actual)
        assertEquals(listOf("stop", "dup-close"), order)
        assertEquals(0, borrowedCloses)
        assertEquals("vpn:rust:runtime", actual.suppressed.single().message)
        assertNull(actual.suppressed.single().cause)
        assertTrue(lease.ownsNative)
        assertTrue(lease.stopUncertain)
        assertFalse(lease.canUseNative)
        assertNull(lease.ownedTun)
        assertThrows(IllegalStateException::class.java) { lease.beginNative() }
        assertThrows(IllegalStateException::class.java) { lease.attach({ throw AssertionError("duplicate called") }) {} }
        lease.stop { order += "retry" }
        lease.stop { fail("unexpected repeated native stop") }
        assertEquals(listOf("stop","dup-close","retry"), order)
        assertFalse(lease.stopUncertain)
        assertFalse(lease.ownsNative)
        borrowed.close()
        assertEquals(1, borrowedCloses)
        lease.beginNative()
        lease.stop {}
    }

    @Test fun closeFailureCannotRetireUnconfirmedNativeOrRepeatOwnedClose() {
        val lease = RustNativeLease<Fd>()
        var closes = 0
        var stops = 0
        lease.beginNative()
        lease.attach({ Fd { closes++; throw IOException("private-fixture") } }) {}
        val cleanup = assertThrows(RustNativeCleanupFailure::class.java) {
            lease.stop { stops++; throw IllegalStateException("private-fixture") }
        }
        assertEquals("vpn:rust:runtime", cleanup.message)
        assertTrue(lease.stopUncertain)
        assertNull(lease.ownedTun)
        lease.stop { stops++ }
        assertEquals(1, closes)
        assertEquals(2, stops)
        assertFalse(lease.ownsNative)
    }

    @Test fun cancellationAndFatalPrimaryAreNotConverted() {
        for (primary in listOf(CancellationException("cancel"), AssertionError("fatal"))) {
            assertSame(primary, safeRustLifecyclePrimary(primary, "vpn:rust:runtime"))
            val actual = assertThrows(Throwable::class.java) {
                failAfterRustCleanup(primary) { throw IOException("private-fixture") }
            }
            assertSame(primary, actual)
            assertEquals("vpn:rust:runtime", actual.suppressed.single().message)
            assertNull(actual.suppressed.single().cause)
        }
        val lease = RustNativeLease<Fd>()
        var closes = 0
        val cancelled = CancellationException("cancel")
        lease.beginNative()
        lease.attach({ Fd { closes++ } }) {}
        assertSame(cancelled, assertThrows(CancellationException::class.java) { lease.stop { throw cancelled } })
        assertTrue(lease.stopUncertain)
        assertEquals(1, closes)
        lease.stop {}
        assertFalse(lease.ownsNative)
        assertEquals(1, closes)
    }

    @Test fun nestedSanitizationPreservesFinitePrimaryAndCleanupReceipt() {
        val inner = safeRustLifecyclePrimary(IOException("private-fixture"), "subscription:rust:loader")
        val first = assertThrows(RustLifecycleFailure::class.java) {
            failAfterRustCleanup(inner) { throw IOException("private-cleanup") }
        }
        assertSame(first, safeRustLifecyclePrimary(first, "vpn:rust:runtime"))
        assertEquals("subscription:rust:loader", first.message)
        assertEquals("vpn:rust:runtime", first.suppressed.single().message)
        assertNull(first.suppressed.single().cause)
    }

    @Test fun closeCancellationDoesNotReplaceEarlierFatalOrDoubleClose() {
        val lease = RustNativeLease<Fd>()
        var closes = 0
        val fatal = AssertionError("fixture-fatal")
        lease.beginNative()
        lease.attach({ Fd { closes++; throw CancellationException("fixture-close") } }) {}
        val actual = assertThrows(AssertionError::class.java) { lease.stop { throw fatal } }
        assertSame(fatal, actual)
        assertEquals("vpn:rust:runtime", actual.suppressed.single().message)
        assertTrue(lease.stopUncertain)
        lease.stop {}
        assertEquals(1, closes)
        assertFalse(lease.ownsNative)
    }

    @Test fun successfulStopReadbackReleasesLeaseEvenIfOwnedCloseFails() {
        val lease = RustNativeLease<Fd>()
        var closes = 0
        lease.beginNative()
        lease.attach({ Fd { closes++; throw IOException("private-fixture") } }) {}
        assertThrows(RustNativeCleanupFailure::class.java) { lease.stop {} }
        assertFalse(lease.ownsNative)
        assertFalse(lease.stopUncertain)
        lease.stop { fail("already stopped") }
        assertEquals(1, closes)
    }
}
