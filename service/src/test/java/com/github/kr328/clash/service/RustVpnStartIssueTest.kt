package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class RustVpnStartIssueTest {
    @Test fun exactCompatibilityPredicateForEveryStoredCombination() {
        for (dns in listOf(false, true)) for (proxy in listOf(false, true))
            for (stack in listOf("system", "gvisor", "mixed", "", "System")) {
                assertEquals(!(dns && !proxy && stack == "system"),
                    RustVpnStartIssue.needsRepair(dns, proxy, stack))
            }
    }

    @Test fun onlyExactRustPrivateCodeIsActionable() {
        val code = RustVpnStartIssue.NETWORK_SETTINGS
        assertTrue(RustVpnStartIssue.isNetworkSettings("rust", code))
        for (engine in listOf("go", "", "RUST", "unknown"))
            assertFalse(RustVpnStartIssue.isNetworkSettings(engine, code))
        for (reason in listOf(null, "", code.uppercase(), "$code ", "prefix:$code", "$code\n", "subscription:rust:options"))
            assertFalse(RustVpnStartIssue.isNetworkSettings("rust", reason))
    }

    @Test fun onlyExactWebsiteOverlayBlockerMayUseSpecificRecoveryText() {
        val code = RustVpnStartIssue.WEBSITE_ROUTES
        assertTrue(RustVpnStartIssue.isWebsiteRoutes("rust", code))
        for (reason in listOf(null, "", "$code ", code.uppercase(), "prefix:$code",
            "subscription:rust:app-routes", "subscription:rust:dns", RustVpnStartIssue.NETWORK_SETTINGS,
            RustVpnStartIssue.PROFILE_SELECTION, RustVpnStartIssue.RUNTIME))
            assertFalse(RustVpnStartIssue.isWebsiteRoutes("rust", reason))
        for (engine in listOf("go", "", "RUST", "unknown"))
            assertFalse(RustVpnStartIssue.isWebsiteRoutes(engine, code))
    }

    @Test fun exactAdmissionReasonsStayProfileIssuesNotNetwork() {
        val profile = listOf("subscription:rust:dns", "subscription:rust:providers", "subscription:rust:options",
            "subscription:rust:credentials", "subscription:rust:protocol", "subscription:rust:rules",
            "subscription:rust:app-routes", "subscription:rust:website-routes", "subscription:rust:format",
            "subscription:rust:geo", "subscription:rust:loader",
            "subscription:storage:recovery", "subscription:storage",
            RustVpnStartIssue.PROFILE_MISSING, RustVpnStartIssue.PROFILE_SELECTION)
        for (code in profile) {
            assertEquals(code, RustVpnStartIssue.configurationReason(code))
            assertEquals(RustVpnStartIssue.Kind.Profile, RustVpnStartIssue.classify("rust", code))
            assertNull(RustVpnStartIssue.classify("go", code))
        }
        assertEquals(RustVpnStartIssue.Kind.Network,
            RustVpnStartIssue.classify("rust", RustVpnStartIssue.NETWORK_SETTINGS))
        assertEquals(RustVpnStartIssue.Kind.Runtime,
            RustVpnStartIssue.classify("rust", "subscription:rust:core"))
        assertEquals(RustVpnStartIssue.Kind.Runtime,
            RustVpnStartIssue.classify("rust", RustVpnStartIssue.PROFILE_RELOAD))
        assertNull(RustVpnStartIssue.classify("rust", null))
    }

    @Test fun unknownExceptionAndCredentialTextNeverReachAStopReceipt() {
        for (value in listOf("secret fixture", "subscription:rust:options secret",
            "https://example.invalid/token=secret", "vpn:rust:network-settings\nsecret", "")) {
            assertEquals(RustVpnStartIssue.RUNTIME, RustVpnStartIssue.configurationReason(value))
            assertEquals(RustVpnStartIssue.RUNTIME, RustVpnStartIssue.runtimeReason(value))
            assertEquals(RustVpnStartIssue.Kind.Runtime, RustVpnStartIssue.classify("rust", value))
        }
        assertEquals(RustVpnStartIssue.NETWORK_SETTINGS,
            RustVpnStartIssue.runtimeReason(RustVpnStartIssue.NETWORK_SETTINGS))
        // A runtime attach failure may not manufacture a profile admission code.
        assertEquals(RustVpnStartIssue.RUNTIME, RustVpnStartIssue.runtimeReason("subscription:rust:options"))
    }
}
