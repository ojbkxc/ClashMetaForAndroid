package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class RustTunReadinessTest {
    private fun rejected(gate: ServiceReadiness, owner: Any) {
        val e = assertThrows(IllegalStateException::class.java) {
            gate.loaded(owner, "synthetic") { fail("unacknowledged TUN published") }
        }
        assertEquals("vpn:rust:runtime", e.message)
        assertNull(gate.readySession())
        assertNull(gate.readySnapshot())
    }

    @Test fun rustRequiresFreshSameOwnerReceipt() {
        val gate = ServiceReadiness()
        val owner = Any()
        val stale = Any()
        assertTrue(gate.begin(owner, requiresTunReceipt = true) {})
        gate.tunAttached(stale, true)
        rejected(gate, owner)
        gate.tunAttached(owner, false)
        assertNull(gate.readySnapshot())
        var calls = 0
        gate.loaded(owner, "fixture") { first -> assertTrue(first); calls++ }
        assertEquals(1, calls)
        val ready = gate.readySnapshot()!!
        assertSame(owner, ready.owner)
        assertEquals(false, ready.tunIpv6)
        rejected(gate, owner)
    }

    @Test fun invalidationAndRevocationRetireReceipt() {
        val gate = ServiceReadiness()
        val owner = Any()
        val next = Any()
        gate.begin(owner, requiresTunReceipt = true) {}
        gate.tunAttached(owner, true)
        gate.invalidateProfile(owner)
        rejected(gate, owner)
        gate.tunAttached(owner, true)
        gate.loaded(owner, "first") {}
        assertEquals(true, gate.readySnapshot()?.tunIpv6)
        gate.invalidateProfile(owner)
        rejected(gate, owner)
        gate.tunAttached(owner, false)
        gate.loaded(owner, "recovered") {}
        gate.quiesce(owner)
        gate.tunAttached(owner, true)
        gate.loaded(owner, "late") { fail("revoked Ready") }
        assertNull(gate.readySession())
        gate.end(owner) {}
        gate.begin(next, requiresTunReceipt = true) {}
        gate.tunAttached(owner, true)
        rejected(gate, next)
        gate.tunAttached(next, false)
        gate.loaded(next, "next") {}
        assertSame(next, gate.readySnapshot()?.owner)
    }

    @Test fun goKeepsLegacyReloadAndProxyOwnerSemantics() {
        val gate = ServiceReadiness()
        val owner = Any()
        gate.begin(owner) {}
        gate.loaded(owner, "proxy") {}
        assertNull(gate.readySnapshot()?.tunIpv6)
        gate.tunAttached(owner, true)
        gate.loaded(owner, "vpn") {}
        gate.invalidateProfile(owner)
        gate.loaded(owner, "reload") { assertTrue(it) }
        assertEquals(true, gate.readySnapshot()?.tunIpv6)
    }
}
