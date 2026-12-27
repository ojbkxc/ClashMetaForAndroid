package com.github.kr328.clash

import com.github.kr328.clash.log.DiagnosticCapturePolicy
import org.junit.Assert.*
import org.junit.Test

class DiagnosticCapturePolicyTest {
    @Test fun onlyVisibleUnboundPageMayAttemptCapture() {
        assertTrue(DiagnosticCapturePolicy.canAttempt(true, false, false, false))
        assertFalse(DiagnosticCapturePolicy.canAttempt(false, false, false, false))
    }

    @Test fun anExistingBindingOrInFlightAttemptIsNeverDuplicated() {
        assertFalse(DiagnosticCapturePolicy.canAttempt(true, false, true, false))
        assertFalse(DiagnosticCapturePolicy.canAttempt(true, false, false, true))
        assertFalse(DiagnosticCapturePolicy.canAttempt(true, true, false, false))
    }

    @Test fun newVisibleLifetimeCanRetryWithoutKeepingBackgroundCapture() {
        assertFalse(DiagnosticCapturePolicy.canAttempt(false, false, false, false))
        assertTrue(DiagnosticCapturePolicy.canAttempt(true, false, false, false))
    }
}
