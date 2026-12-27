package com.github.kr328.clash

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelLoginGateTest {
    @Test fun earlierVerificationCannotReplaceNewerAccount() {
        val gate = PanelLoginGate()
        val old = gate.next()
        val next = gate.next()
        assertFalse(gate.isLatest(old))
        assertTrue(gate.isLatest(next))
    }

    @Test fun navigatingOrLosingThePageCredentialInvalidatesInflightVerification() {
        val gate = PanelLoginGate()
        assertFalse(gate.isLatest(0))
        val old = gate.next()
        gate.invalidate()
        assertFalse(gate.isLatest(old))
        assertTrue(gate.isLatest(gate.next()))
    }
}
