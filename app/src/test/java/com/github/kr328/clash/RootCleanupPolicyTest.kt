package com.github.kr328.clash

import com.github.kr328.clash.design.model.RootCleanupPolicy
import org.junit.Assert.*
import org.junit.Test

class RootCleanupPolicyTest {
    @Test fun failedEnableCanOnlyRetryCleanupEvenThoughSavedSwitchIsOff() {
        assertFalse(RootCleanupPolicy.nextEnabled(savedEnabled = false, cleanupPending = true))
    }

    @Test fun failedDisableKeepsSavedIntentAndCanRetryCleanup() {
        assertFalse(RootCleanupPolicy.maySaveSwitch(operationVerified = false))
        assertFalse(RootCleanupPolicy.nextEnabled(savedEnabled = true, cleanupPending = true))
    }

    @Test fun newEnablesUnavailableButLegacyAndPendingCleanupRemainAccessible() {
        assertFalse(RootCleanupPolicy.canInteract(true, false, false, false))
        assertTrue(RootCleanupPolicy.canInteract(true, false, true, false))
        assertTrue(RootCleanupPolicy.canInteract(true, false, false, true))
        assertFalse(RootCleanupPolicy.canInteract(false, false, true, true))
        assertFalse(RootCleanupPolicy.canInteract(true, true, true, true))
    }

    @Test fun intentCalculationIsIndependentFromAvailability() {
        assertTrue(RootCleanupPolicy.nextEnabled(savedEnabled = false, cleanupPending = false))
        assertFalse(RootCleanupPolicy.nextEnabled(savedEnabled = true, cleanupPending = false))
        assertTrue(RootCleanupPolicy.maySaveSwitch(operationVerified = true))
    }
}
