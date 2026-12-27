package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.module.NetworkPublication
import com.github.kr328.clash.service.clash.module.NetworkSelection
import org.junit.Assert.*
import org.junit.Test

class NetworkHandoffRegressionTest {
    @Test fun conflatedFallbackAndReturnNeverReviveOldProbe() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        paths.available("wifi", 0, true, listOf("dns-w"))
        paths.available("cell", 4, true, listOf("dns-c"))
        val old = paths.best()
        publication.accept(old)
        // No consumer best() call between callbacks: a real temporary
        // selection switch can be conflated into one final update.
        paths.capabilities("wifi", 0, false)
        paths.capabilities("wifi", 0, true)
        val current = paths.best()
        assertEquals("wifi", current.network)
        assertFalse(paths.isProbePath(old))
        assertTrue(paths.isProbePath(current))
        assertFalse(publication.accept(current).resetConnections)
    }

    @Test fun blockedOrSuspendedSameHandleRequiresFreshPathAfterRecovery() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        paths.available("cell", 4, true, listOf("dns"))
        val old = paths.best()
        publication.accept(old)
        paths.blocked("cell", true)
        paths.blocked("cell", false)
        assertFalse(paths.isProbePath(old))
        val recovered = paths.best()
        assertTrue(publication.accept(recovered).resetConnections)

        paths.capabilities("cell", null, false)
        paths.capabilities("cell", 4, true)
        assertFalse(paths.isProbePath(recovered))
        assertTrue(publication.accept(paths.best()).resetConnections)
    }

    @Test fun dnsAndNat64AdditionInvalidateMeasurementsNotEstablishedTraffic() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val link = NetworkSelection.LinkPath("cell0", setOf("ipv6|gw"))
        paths.available("cell", 4, true, listOf("dns-old"), path = link)
        val old = paths.best()
        publication.accept(old)
        paths.dns("cell", listOf("dns-new"), link)
        val updatedDns = paths.best()
        assertFalse(paths.isProbePath(old))
        assertEquals(NetworkPublication.Change(false, false, true), publication.accept(updatedDns))
        paths.dns("cell", listOf("dns-new"), link.copy(nat64Prefix = "64:ff9b::/96"))
        val withNat64 = paths.best()
        assertFalse(paths.isProbePath(updatedDns))
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(withNat64))
        paths.dns("cell", listOf("dns-new"), link.copy(nat64Prefix = "2001:db8:64::/96"))
        val replaced = paths.best()
        assertFalse(paths.isProbePath(withNat64))
        assertTrue(publication.accept(replaced).resetConnections)
        repeat(20) {
            paths.dns("cell", listOf("dns-new"), link.copy(nat64Prefix = "2001:db8:64::/96"))
            assertEquals(NetworkPublication.Change(false, false, false), publication.accept(paths.best()))
            assertTrue(paths.isProbePath(replaced))
        }
    }
}
