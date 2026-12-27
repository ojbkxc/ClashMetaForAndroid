package com.github.kr328.clash.common

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class RootSessionTest {
    private data class FakeShell(var live: Boolean = true, var root: Boolean = true)
    private class Harness {
        var opened = 0
        var closed = 0
        var candidate = FakeShell()
        var uidResult = 0 to "0"
        var denied = false
        val session = RootSession(
            open = {
                opened++
                check(!denied)
                candidate
            },
            liveRoot = { it.live && it.root },
            verifyUid = { uidResult },
            close = { closed++ },
        )
    }

    @Test
    fun passiveReadsNeverStartShell() {
        val h = Harness()
        repeat(3) { assertNull(h.session.current()) }
        assertEquals(0, h.opened)
    }

    @Test
    fun authorizedLiveShellIsReusedWithoutClosingOrRequestingAgain() {
        val h = Harness()
        assertTrue(h.session.authorizeFromUserAction())
        assertTrue(h.session.authorizeFromUserAction())
        assertSame(h.candidate, h.session.current())
        assertEquals(1, h.opened)
        assertEquals(0, h.closed)
    }

    @Test
    fun exitZeroWithWrongUidOrNonRootShellIsNotAuthorization() {
        val h = Harness()
        h.uidResult = 0 to "2000"
        assertFalse(h.session.authorizeFromUserAction())
        assertNull(h.session.current())
        h.candidate = FakeShell(root = false)
        h.uidResult = 0 to "0"
        assertFalse(h.session.authorizeFromUserAction())
        assertNull(h.session.current())
        assertEquals(2, h.closed)
    }

    @Test
    fun denialDoesNotRetryOrCreateAShellDuringLaterReads() {
        val h = Harness()
        h.denied = true
        assertFalse(h.session.authorizeFromUserAction())
        assertNull(h.session.current())
        assertEquals(1, h.opened)
    }

    @Test
    fun revokedOrDeadSessionIsDiscardedUntilNextExplicitRequest() {
        val h = Harness()
        assertTrue(h.session.authorizeFromUserAction())
        h.candidate.live = false
        assertNull(h.session.current())
        assertNull(h.session.current())
        assertEquals(1, h.opened)
        assertEquals(1, h.closed)
        h.candidate = FakeShell()
        assertTrue(h.session.authorizeFromUserAction())
        assertEquals(2, h.opened)
    }
}
