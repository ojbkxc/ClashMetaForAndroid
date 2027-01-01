package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class ColdImportSystemDnsTest {
    @Test fun defaultPhysicalNetworkSuppliesOnlyObservedLiterals() {
        assertEquals(listOf("192.0.2.53", "2001:db8::53"), readStableColdDns({ "wifi" }, { it == "wifi" }) {
            listOf("192.0.2.53", "192.0.2.53", "2001:db8::53")
        })
    }
    @Test fun externalVpnAndMissingDefaultNeverReadDns() {
        assertTrue(readStableColdDns({ "external-vpn" }, { false }) { error("VPN cannot supply cold DNS") }.isEmpty())
        assertTrue(readStableColdDns<String>({ null }, { error("no path") }) { error("no path") }.isEmpty())
    }
    @Test fun disappearingDefaultMustNotUseStaleDns() {
        var network: String? = "wifi"
        assertTrue(readStableColdDns({ network }, { true }) { network = null; listOf("192.0.2.53") }.isEmpty())
    }
    @Test fun changedDefaultMustNotFallOverToOtherNetwork() {
        var network = "wifi"
        val reads = mutableListOf<String>()
        val dns = readStableColdDns({ network }, { true }) { reads += it; network = "cell"; listOf("192.0.2.53") }
        assertTrue(dns.isEmpty()); assertEquals(listOf("wifi"), reads)
    }
    @Test fun sameHandleDnsChangeAndLostEligibilityRejected() {
        var reads = 0
        assertTrue(readStableColdDns({ "wifi" }, { true }) { listOf(if (++reads == 1) "192.0.2.53" else "192.0.2.54") }.isEmpty())
        var eligible = true
        assertTrue(readStableColdDns({ "wifi" }, { eligible }) { eligible = false; listOf("192.0.2.53") }.isEmpty())
    }
    @Test fun noRouteOrKnownEmptyProvideNoDns() {
        assertTrue(readStableColdDns({ "wifi" }, { true }) { null }.isEmpty())
        assertTrue(readStableColdDns({ "wifi" }, { true }) { emptyList() }.isEmpty())
    }
}
