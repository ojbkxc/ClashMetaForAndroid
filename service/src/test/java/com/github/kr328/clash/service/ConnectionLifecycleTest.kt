package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.module.NetworkPublication
import com.github.kr328.clash.service.clash.module.NetworkObserverOwnership
import com.github.kr328.clash.service.clash.module.NetworkSelection
import org.junit.Assert.*
import org.junit.Test

class ConnectionLifecycleTest {
    @Test fun onlyReleasedOwnerEmitsStopJournalAndBroadcast() {
        val gate = ServiceReadiness()
        val first = Any()
        val rejected = Any()
        val replacement = Any()
        val releases = mutableListOf<String>()

        assertTrue(gate.begin(first) {})
        gate.loaded(first, "working") {}
        assertFalse(gate.begin(rejected) {})
        // Rejected instance's onDestroy must not announce the live VPN stopped.
        assertFalse(gate.end(rejected) { releases.add("rejected stop") })
        assertEquals("working", gate.currentProfile())
        assertTrue(releases.isEmpty())

        assertTrue(gate.end(first) {
            releases.add("stop journal")
            releases.add("stop broadcast")
        })
        assertTrue(gate.begin(replacement) {})
        gate.loaded(replacement, "replacement") {}
        // A late onDestroy from the old session cannot misreport the new VPN.
        assertFalse(gate.end(first) { releases.add("stale stop") })
        assertSame(replacement, gate.readySession()?.first)
        assertEquals(listOf("stop journal", "stop broadcast"), releases)
    }

    @Test fun warmingUpCannotAppearReadyAndDuplicateServiceCannotStopOwner() {
        val gate = ServiceReadiness()
        val owner = Any()
        val other = Any()
        val events = mutableListOf<String>()
        assertTrue(gate.begin(owner) { events.add("claim") })
        assertNull(gate.currentProfile())
        assertFalse(gate.begin(other) { fail("duplicate claim") })
        gate.loaded(other, "wrong") { fail("foreign start") }
        assertFalse(gate.end(other) { fail("foreign stop") })
        gate.loaded(owner, "first") { first -> if (first) events.add("started"); events.add("profile") }
        assertEquals("first", gate.currentProfile())
        gate.loaded(owner, "new") { first -> assertFalse(first); events.add("profile") }
        assertEquals("new", gate.currentProfile())
        gate.quiesce(owner)
        assertNull(gate.currentProfile())
        gate.loaded(owner, "late") { fail("late load during shutdown") }
        assertTrue(gate.end(owner) { events.add("stopped") })
        assertNull(gate.currentProfile())
        assertTrue(gate.begin(other) {})
        gate.loaded(owner, "stale") { fail("late load after stop must be ignored") }
        assertNull(gate.currentProfile())
        assertEquals(listOf("claim", "started", "profile", "profile", "stopped"), events)
    }

    @Test fun startupFailureAndMonitoredColdRestartNeverPublishOldName() {
        val gate = ServiceReadiness()
        val vpn = Any()
        assertTrue(gate.begin(vpn) {})
        assertTrue(gate.end(vpn) {})
        gate.loaded(vpn, "old") { fail("failed startup announced ready") }
        assertNull(gate.currentProfile())
        val replacement = Any()
        assertTrue(gate.begin(replacement) {})
        gate.loaded(replacement, "new") { assertTrue(it) }
        assertEquals("new", gate.currentProfile())
    }

    @Test fun validatedCellularBeatsCaptiveWifiButHealthyWifiWinsAgain() {
        val routes = NetworkSelection<String>()
        routes.available("wifi", 0, false, listOf("w"))
        routes.available("cell", 4, true, listOf("c"))
        assertEquals("cell", routes.best().network)
        routes.capabilities("wifi", 0, true)
        assertEquals("wifi", routes.best().network)
        routes.losing("wifi")
        assertEquals("cell", routes.best().network)
        routes.lost("wifi")
        routes.dns("wifi", listOf("late"))
        routes.capabilities("wifi", 0, true)
        assertEquals("cell", routes.best().network)
        assertEquals(listOf("c"), routes.best().dns)
        routes.lost("cell")
        assertNull(routes.best().network)
        assertTrue(routes.best().dns.isEmpty())
    }

    @Test fun firstAvailabilityIsNotASwitchLossAndRecoveryInvalidateEvenForSameHandle() {
        val routes = NetworkSelection<String>()
        val p = NetworkPublication<String>()
        assertFalse(p.accept(routes.best()).resetConnections)
        routes.available("wifi", 0, true, listOf("w"))
        assertEquals(NetworkPublication.Change(true, false, true), p.accept(routes.best()))
        assertEquals(NetworkPublication.Change(false, false, false), p.accept(routes.best()))
        routes.dns("wifi", emptyList())
        assertEquals(NetworkPublication.Change(false, false, true), p.accept(routes.best()))
        routes.lost("wifi")
        assertEquals(NetworkPublication.Change(true, true, false), p.accept(routes.best()))
        routes.available("wifi", 0, true, listOf("w"))
        assertEquals(NetworkPublication.Change(true, true, true), p.accept(routes.best()))
        routes.lost("wifi")
        routes.available("wifi", 0, true, listOf("w"))
        assertEquals(NetworkPublication.Change(true, true, false), p.accept(routes.best()))
    }

    @Test fun capabilityBeforeLinkPropertiesDoesNotReplaceWorkingDnsOrResetConnections() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        paths.available("cell", 4, true, listOf("c"))
        publication.accept(paths.best())
        paths.available("wifi", null, false, emptyList(), linksKnown = false)
        paths.capabilities("wifi", 0, true)
        assertEquals("cell", paths.best().network)
        assertFalse(publication.accept(paths.best()).resetConnections)
        paths.dns("wifi", listOf("w"))
        assertEquals("wifi", paths.best().network)
        assertTrue(publication.accept(paths.best()).resetConnections)
    }

    @Test fun latePreviousObserverCannotClearReplacementDnsOrResetItsPath() {
        val owners = NetworkObserverOwnership()
        val old = Any()
        val replacement = Any()
        owners.claim(old) {}
        assertTrue(owners.publish(old) {})
        owners.claim(replacement) {}
        assertFalse(owners.publish(old) { fail("old network reset") })
        owners.release(old) { fail("clear replacement DNS") }
        assertTrue(owners.publish(replacement) {})
        var cleaned = false
        owners.release(replacement) { cleaned = true }
        assertTrue(cleaned)
        assertFalse(owners.publish(replacement) { fail("publish after release") })
    }

    @Test fun equivalentAndUnrelatedCallbacksDoNotTriggerResetsOrRebinds() {
        val routes = NetworkSelection<String>()
        val p = NetworkPublication<String>()
        routes.available("original", 0, true, listOf("d"))
        p.accept(routes.best())
        routes.available("original", null, false, emptyList())
        assertEquals(NetworkPublication.Change(false, false, false), p.accept(routes.best()))
        routes.available("other", null, false, emptyList())
        repeat(100) {
            routes.capabilities("other", 0, true)
            routes.dns("other", listOf("unused"))
            val current = routes.best()
            assertEquals("original", current.network)
            assertEquals(NetworkPublication.Change(false, false, false), p.accept(current))
        }
        routes.lost("original")
        val selected = routes.best()
        assertEquals("other", selected.network)
        assertTrue(p.accept(selected).resetConnections)
    }

    @Test fun defaultRouterOrInterfaceReplacementOnSameHandleInvalidatesExactlyOnce() {
        val routes = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val initial = NetworkSelection.LinkPath("wlan0", setOf("ipv4|gateway1", "ipv6|gateway2"))
        routes.available("wifi", 0, true, listOf("d1"), path = initial)
        val old = routes.best()
        publication.accept(old)
        routes.dns("wifi", listOf("d2"), initial.copy(defaultRoutes = setOf("ipv6|gateway2", "ipv4|gateway1")))
        assertEquals(NetworkPublication.Change(false, false, true), publication.accept(routes.best()))
        assertFalse(routes.isProbePath(old))
        assertTrue(routes.isProbePath(routes.best()))

        val moved = initial.copy(defaultRoutes = setOf("ipv4|gateway3", "ipv6|gateway2"))
        routes.dns("wifi", listOf("d2"), moved)
        assertEquals(NetworkPublication.Change(true, true, false), publication.accept(routes.best()))
        assertFalse(routes.isProbePath(old))
        repeat(10) {
            routes.dns("wifi", listOf("d2"), moved)
            assertEquals(NetworkPublication.Change(false, false, false), publication.accept(routes.best()))
        }
        routes.dns("wifi", listOf("d2"), moved.copy(interfaceName = "wlan1"))
        assertTrue(publication.accept(routes.best()).resetConnections)
    }

    @Test fun unrelatedRouterReplacementAndLinkInitializationAreNotSwitches() {
        val routes = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        routes.available("wifi", 0, true, listOf("w"))
        publication.accept(routes.best())
        val known = NetworkSelection.LinkPath("wlan0", setOf("default"))
        routes.dns("wifi", listOf("w"), known)
        assertFalse(publication.accept(routes.best()).resetConnections)
        routes.available("cell", 4, true, listOf("c"), path = NetworkSelection.LinkPath("cell0", setOf("one")))
        routes.dns("cell", listOf("c"), NetworkSelection.LinkPath("cell0", setOf("two")))
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(routes.best()))
    }

    @Test fun blockedWifiCannotSupplyDnsOrProbeUntilUnblocked() {
        val routes = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        routes.available("wifi", 0, true, listOf("w"))
        routes.available("cell", 4, true, listOf("c"))
        val wifi = routes.best()
        publication.accept(wifi)

        routes.blocked("wifi", true)
        assertFalse(routes.isProbePath(wifi))
        assertEquals("cell", routes.best().network)
        assertEquals(listOf("c"), routes.best().dns)
        assertTrue(publication.accept(routes.best()).resetConnections)
        routes.available("wifi", null, false, emptyList())
        routes.blocked("wifi", true)
        assertFalse(publication.accept(routes.best()).resetConnections)
        routes.blocked("cell", true)
        assertNull(routes.best().network)
        assertTrue(routes.best().dns.isEmpty())
        assertTrue(publication.accept(routes.best()).resetConnections)
        routes.blocked("wifi", false)
        assertEquals("wifi", routes.best().network)
        assertTrue(publication.accept(routes.best()).resetConnections)
    }

    @Test fun addingAnIpv6DefaultRouterDoesNotCloseExistingIpv4Traffic() {
        val routes = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        routes.available("wifi", 0, true, listOf("d"), path = NetworkSelection.LinkPath("wlan0", setOf("ipv4|a")))
        publication.accept(routes.best())
        routes.dns("wifi", listOf("d"), NetworkSelection.LinkPath("wlan0", setOf("ipv4|a", "ipv6|b")))
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(routes.best()))
        routes.dns("wifi", listOf("d"), NetworkSelection.LinkPath("wlan0", setOf("ipv6|b")))
        assertTrue(publication.accept(routes.best()).resetConnections)
    }

    @Test fun readySnapshotHasTheActualWinningOwnerAndNeverAnUnreadyOwner() {
        val gate = ServiceReadiness()
        val vpn = Any()
        val proxy = Any()
        gate.begin(vpn) {}
        assertNull(gate.readySession())
        assertFalse(gate.begin(proxy) {})
        gate.loaded(proxy, "wrong") {}
        assertNull(gate.readySession())
        gate.loaded(vpn, "first") {}
        assertSame(vpn, gate.readySession()?.first)
        assertEquals("first", gate.readySession()?.second)
        gate.quiesce(vpn)
        assertNull(gate.readySession())
        gate.end(vpn) {}
        gate.begin(proxy) {}
        gate.loaded(proxy, "second") {}
        assertSame(proxy, gate.readySession()?.first)
    }
}
