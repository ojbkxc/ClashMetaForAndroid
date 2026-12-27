package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.module.NetworkPublication
import com.github.kr328.clash.service.clash.module.NetworkObserverOwnership
import com.github.kr328.clash.service.clash.module.NetworkSelection
import org.junit.Assert.*
import org.junit.Test

class ConnectionLifecycleTest {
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
}
