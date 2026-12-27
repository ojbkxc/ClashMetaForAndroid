package com.github.kr328.clash

import com.github.kr328.clash.util.dispatchVpnStart
import org.junit.Assert.*
import org.junit.Test

class VpnStartAuthorizationTest {
    @Test fun requiredConsentNeverStartsService() {
        val consent = Any()
        assertSame(consent, dispatchVpnStart({ consent }) { fail("Started without VPN consent") })
    }

    @Test fun validConsentDispatchesOnlyAfterPrepare() {
        val steps = mutableListOf<String>()
        assertNull(dispatchVpnStart<Any>({ steps.add("prepare"); null }) { steps.add("start") })
        assertEquals(listOf("prepare", "start"), steps)
    }

    @Test fun revokedOrFailedAuthorizationDoesNotDispatchFallback() {
        val failure = SecurityException("VPN permission revoked")
        try {
            dispatchVpnStart<Any>({ throw failure }) { fail("Started after refused prepare") }
            fail("Failure was suppressed")
        } catch (error: SecurityException) {
            assertSame(failure, error)
        }
    }

    @Test fun serviceDispatchFailurePropagatesInsteadOfReportingRunning() {
        val failure = IllegalStateException("Service unavailable")
        try {
            dispatchVpnStart<Any>({ null }) { throw failure }
            fail("Failure was suppressed")
        } catch (error: IllegalStateException) {
            assertSame(failure, error)
        }
    }
}
