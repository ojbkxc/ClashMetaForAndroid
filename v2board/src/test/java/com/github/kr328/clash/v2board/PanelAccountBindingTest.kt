package com.github.kr328.clash.v2board

import org.junit.Assert.*
import org.junit.Test

class PanelAccountBindingTest {
    @Test fun absentOrBlankEmailCannotReplaceKnownAccount() {
        val verified = "fixture@example.invalid"
        assertTrue(PanelAccountBinding.accepts(verified, null))
        assertTrue(PanelAccountBinding.accepts(verified, ""))
        assertTrue(PanelAccountBinding.accepts(verified, "   "))
    }

    @Test fun verifiedAccountRejectsDifferentSubscriptionIdentity() {
        val verified = "fixture@example.invalid"
        assertFalse(PanelAccountBinding.accepts(verified, "other@example.invalid"))
        assertTrue(PanelAccountBinding.accepts(verified, "  FIXTURE@EXAMPLE.INVALID  "))
    }

    @Test fun firstWebLoginMayEstablishPreviouslyUnknownIdentity() {
        assertTrue(PanelAccountBinding.accepts("", "fixture@example.invalid"))
        assertTrue(PanelAccountBinding.accepts("", null))
    }
}
