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
}
