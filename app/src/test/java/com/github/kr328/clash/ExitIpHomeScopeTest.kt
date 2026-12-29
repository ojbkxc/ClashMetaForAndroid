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
    @Test fun v4StaysWholeAndLongV6KeepsBothEnds() {
        assertEquals("123.123.123.123", compactHomeIp("123.123.123.123"))
        val v6="2001:4860:1234:5678:9abc:def0:1234:5678"
        assertEquals("2001:4860:…1234:5678", compactHomeIp(v6))
        assertEquals("2001:4860::1", compactHomeIp("2001:4860::1"))
    }
}
