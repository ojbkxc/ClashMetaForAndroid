package com.github.kr328.clash.v2board

import org.junit.Assert.*
import org.junit.Test

class VerifiedBalanceTest {
    @Test fun unknownAndConfirmedZeroAreDistinct() {
        val balance = VerifiedBalance()
        assertNull(balance.current())
        assertTrue(balance.accept(balance.begin(), 0))
        assertEquals(0, balance.current())
        assertFalse(balance.accept(balance.begin(), -1))
        assertEquals(0, balance.current())
    }

    @Test fun logoutOrAccountChangeRejectsAnOldResponseEvenWithSameCredential() {
        val balance = VerifiedBalance()
        assertTrue(balance.accept(balance.begin(), 12345))
        val old = balance.begin()
        balance.clear()
        assertNull(balance.current())
        assertFalse(balance.accept(old, 12345))
        assertTrue(balance.accept(balance.begin(), 1))
        assertFalse(balance.accept(old, 999))
        assertEquals(1, balance.current())
    }

    @Test fun olderConcurrentResponseCannotOverwriteOrClearNewerBalance() {
        val balance = VerifiedBalance()
        val older = balance.begin()
        val newer = balance.begin()
        assertTrue(balance.accept(newer, 100))
        assertFalse(balance.accept(older, 200))
        balance.invalidate(older)
        assertEquals(100, balance.current())
        balance.invalidate(newer)
        assertNull(balance.current())
    }

    @Test fun identitySeparatesRepeatedLoginAndDifferentOriginPairs() {
        val first = SessionIdentity("fixture", "https://page.test", "https://api.test", 1)
        assertNotEquals(first, first.copy(revision = 2))
        assertNotEquals(first, first.copy(apiOrigin = "https://next.test"))
    }
}
