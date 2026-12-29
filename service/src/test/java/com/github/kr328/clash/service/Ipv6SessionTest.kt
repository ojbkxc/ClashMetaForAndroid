package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class Ipv6SessionTest {
    @Test fun rustDoesNotAdvertiseUnsupportedIpv6DnsTransport() {
        val disabled = VpnIpv6Plan.create(false, true)
        assertFalse(disabled.enabled)
        assertFalse(disabled.advertiseIpv6Dns)
        val enabled = VpnIpv6Plan.create(true, true)
        assertTrue(enabled.enabled)
        assertFalse(enabled.advertiseIpv6Dns)
    }

    @Test fun goKeepsItsExistingIpv6DnsBehavior() {
        assertEquals(false, VpnIpv6Plan.create(false, false).advertiseIpv6Dns)
        assertEquals(true, VpnIpv6Plan.create(true, false).advertiseIpv6Dns)
    }

    @Test fun statusOnlyReportsAttachedReadyOwnerAndDistinguishesFalseFromUnknown() {
        val gate = ServiceReadiness()
        val vpn = Any()
        val stale = Any()
        gate.begin(vpn) {}
        gate.tunAttached(stale, true)
        gate.tunAttached(vpn, false)
        assertNull(gate.readySnapshot())
        gate.loaded(vpn, "fixture") {}
        assertEquals(false, gate.readySnapshot()?.tunIpv6)
        gate.tunAttached(stale, true)
        assertEquals(false, gate.readySnapshot()?.tunIpv6)
        gate.invalidateProfile(vpn)
        assertNull(gate.readySnapshot())
        gate.loaded(vpn, "updated") {}
        assertEquals(false, gate.readySnapshot()?.tunIpv6)
        gate.quiesce(vpn)
        gate.tunAttached(vpn, true)
        gate.loaded(vpn, "late") {}
        assertNull(gate.readySnapshot())
        gate.end(vpn) {}
        gate.begin(stale) {}
        gate.loaded(stale, "proxy-only") {}
        assertNull(gate.readySnapshot()?.tunIpv6)
    }

    @Test fun aNewConfirmedIpv6SessionDoesNotInheritPreviousValue() {
        val gate = ServiceReadiness()
        val old = Any()
        val next = Any()
        gate.begin(old) {}
        gate.tunAttached(old, false)
        gate.end(old) {}
        gate.begin(next) {}
        gate.tunAttached(old, false)
        gate.tunAttached(next, true)
        gate.loaded(next, "fixture") {}
        assertEquals(true, gate.readySnapshot()?.tunIpv6)
    }
}
