package com.github.kr328.clash

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NativePanelLoginInputTest {
    @Test fun validEmailAndPasswordDoNotRequireASpecificDomain() {
        assertNull(NativePanelLoginInput.issue("synthetic@example.test", " exact password "))
    }

    @Test fun boundsAndMissingInputsAreRejected() {
        val invalidAddresses = listOf("", "synthetic@", "@example.test", "a@@b", "a b@example.test", "a\n@example.test",
            "界".repeat(107) + "@example.test")
        for (address in invalidAddresses) {
            assertEquals(NativePanelLoginInput.Issue.Email, NativePanelLoginInput.issue(address, "synthetic"))
        }
        assertEquals(NativePanelLoginInput.Issue.Password,
            NativePanelLoginInput.issue("synthetic@example.test", ""))
        assertEquals(NativePanelLoginInput.Issue.Password,
            NativePanelLoginInput.issue("synthetic@example.test", "a\u0000b"))
        assertEquals(NativePanelLoginInput.Issue.Password,
            NativePanelLoginInput.issue("synthetic@example.test", "x".repeat(4097)))
        assertEquals(NativePanelLoginInput.Issue.Password,
            NativePanelLoginInput.issue("synthetic@example.test", "😀".repeat(1025)))
        assertNull(NativePanelLoginInput.issue("synthetic@example.test", "😀".repeat(1024)))
    }

    @Test fun onlyKnownFixedFailureCodesAffectPresentation() {
        val cases = mapOf(
            "panel:credentials" to NativePanelLoginInput.Failure.Credentials,
            "panel:browser-required" to NativePanelLoginInput.Failure.Challenge,
            "panel:rate-limit" to NativePanelLoginInput.Failure.RateLimited,
            "panel:login-rejected" to NativePanelLoginInput.Failure.Rejected,
            "panel:account-mismatch" to NativePanelLoginInput.Failure.AccountMismatch,
            "panel:invalid" to NativePanelLoginInput.Failure.InvalidResponse,
            "panel:html" to NativePanelLoginInput.Failure.InvalidResponse,
            "subscription:cert" to NativePanelLoginInput.Failure.Certificate,
            "subscription:storage" to NativePanelLoginInput.Failure.Storage,
            "Account changed" to NativePanelLoginInput.Failure.AccountChanged,
            "subscription:network" to NativePanelLoginInput.Failure.Unavailable,
            "arbitrary example server message" to NativePanelLoginInput.Failure.Unknown,
            null to NativePanelLoginInput.Failure.Unknown
        )
        cases.forEach { (code, expected) ->
            assertEquals(expected, NativePanelLoginInput.failure(code))
        }
    }
}
