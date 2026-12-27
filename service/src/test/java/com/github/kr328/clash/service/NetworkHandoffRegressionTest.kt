package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.module.NetworkPublication
import com.github.kr328.clash.service.clash.module.NetworkSelection
import com.github.kr328.clash.service.clash.module.updateLegacyUnderlyingNetwork
import org.junit.Assert.*
import org.junit.Test

class NetworkHandoffRegressionTest {
    @Test fun validatedWifiWithoutDefaultRouteNeverDisplacesUsableCellular() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val wifi = NetworkSelection.LinkPath("wlan0", emptySet())
        val cell = NetworkSelection.LinkPath("rmnet0", setOf("ipv6|gw"), "64:ff9b::/96")

        // Captive/validation updates may lag the actual router state. An
        // IPv6-only cellular link is still a usable underlay at this point.
        paths.available("cell", 4, false, listOf("cell-dns"), path = cell)
        val old = paths.best()
        publication.accept(old)
        paths.available("wifi", 0, true, listOf("stale-wifi-dns"), path = wifi)
        assertEquals("cell", paths.best().network)
        assertEquals(listOf("cell-dns"), paths.best().dns)
        assertTrue(paths.isProbePath(old))
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(paths.best()))

        paths.dns("wifi", listOf("wifi-dns"), wifi.copy(defaultRoutes = setOf("ipv4|gw")))
        val current = paths.best()
        assertEquals("wifi", current.network)
        assertEquals(listOf("wifi-dns"), current.dns)
        assertFalse(paths.isProbePath(old))
        assertTrue(paths.isProbePath(current))
        assertEquals(NetworkPublication.Change(true, true, true), publication.accept(current))
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(paths.best()))
    }

    @Test fun routeDisappearanceAndRestorationDoNotReviveStaleDnsOrMeasurements() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val wifi = NetworkSelection.LinkPath("wlan0", setOf("ipv4|gw"))
        paths.available("wifi", 0, true, listOf("wifi-dns"), path = wifi)
        val initial = paths.best()
        publication.accept(initial)

        // Router is removed before onLost/capability invalidation, commonly
        // during Wi-Fi reassociation or a transient loss of the radio link.
        paths.dns("wifi", listOf("wifi-dns"), wifi.copy(defaultRoutes = emptySet()))
        assertNull(paths.best().network)
        assertTrue(paths.best().dns.isEmpty())
        assertFalse(paths.isProbePath(initial))
        assertFalse(paths.isProbePath(paths.best()))
        assertEquals(NetworkPublication.Change(true, true, true), publication.accept(paths.best()))

        paths.dns("wifi", listOf("wifi-dns"), wifi)
        val restored = paths.best()
        assertFalse(paths.isProbePath(initial))
        assertTrue(paths.isProbePath(restored))
        assertEquals(NetworkPublication.Change(true, true, true), publication.accept(restored))

        // Both callbacks can also arrive before a conflated consumer wakes.
        paths.dns("wifi", listOf("wifi-dns"), wifi.copy(defaultRoutes = emptySet()))
        paths.dns("wifi", listOf("wifi-dns"), wifi)
        val conflated = paths.best()
        assertFalse(paths.isProbePath(restored))
        assertTrue(paths.isProbePath(conflated))
        assertEquals(NetworkPublication.Change(true, true, false), publication.accept(conflated))
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(paths.best()))
    }

    @Test fun legacyVpnUnderlayRejectionFallsBackToSystemDefaultAtMostOnce() {
        val calls = mutableListOf<String?>()
        assertTrue(updateLegacyUnderlyingNetwork("wifi") { network ->
            calls += network
            true
        })
        assertEquals(listOf("wifi"), calls)

        calls.clear()
        assertTrue(updateLegacyUnderlyingNetwork("wifi") { network ->
            calls += network
            network == null
        })
        assertEquals(listOf("wifi", null), calls)

        calls.clear()
        assertTrue(updateLegacyUnderlyingNetwork("cell") { network ->
            calls += network
            if (network != null) throw IllegalArgumentException("stale network")
            true
        })
        assertEquals(listOf("cell", null), calls)

        calls.clear()
        assertFalse(updateLegacyUnderlyingNetwork<String>(null) { network ->
            calls += network
            throw SecurityException("VPN revoked")
        })
        assertEquals(listOf<String?>(null), calls)

        calls.clear()
        assertFalse(updateLegacyUnderlyingNetwork("wifi") { network ->
            calls += network
            false
        })
        assertEquals(listOf("wifi", null), calls)
    }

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
