package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test
class ExitIpHomeScopeTest {
    private val initial = ExitIpHomeScope("go","test","Rule","node1",9,10)
    @Test fun onlySameConfirmedScopeCanReappear() {
        assertTrue(initial.matches(initial))
        for (other in listOf(initial.copy(engine="rust"),initial.copy(profile="other"),
            initial.copy(mode="Global"),initial.copy(node="node2"),
            initial.copy(session=11), initial.copy(network=12))) assertFalse(initial.matches(other))
        val missing = initial.copy(node=null)
        assertFalse(missing.matches(missing))
    }
    @Test fun v4AndLongV6RemainExact() {
        val ip4 = "123.123.123.123"
        val ip6 = "2001:4860:1234:5678:9abc:def0:1234:5678"
        assertEquals(ip4, ExitIpResult.parse(ip4, null, 1L)?.address)
        assertEquals(ip6, ExitIpResult.parse(ip6, null, 1L)?.address)
    }
}
