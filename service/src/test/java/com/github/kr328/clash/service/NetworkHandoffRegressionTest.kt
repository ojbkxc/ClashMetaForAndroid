package com.github.kr328.clash.service

import com.github.kr328.clash.service.clash.module.NetworkPublication
import com.github.kr328.clash.service.clash.module.NetworkSelection
import com.github.kr328.clash.service.clash.module.SelectedPathDiagnosticPublication
import com.github.kr328.clash.service.clash.module.soleIpv4Source
import com.github.kr328.clash.service.clash.module.updateLegacyUnderlyingNetwork
import java.net.InetAddress
import org.junit.Assert.*
import org.junit.Test

class NetworkHandoffRegressionTest {
    @Test fun orderedAndroidCallbacksPublishInitialKnownValidationAndUnblockedBaseline() {
        val paths = NetworkSelection<String>()
        val diagnostics = SelectedPathDiagnosticPublication()
        fun consume() = diagnostics.observe(paths.diagnosticSnapshot(paths.best()))
        assertEquals(SelectedPathDiagnosticPublication.Change(0), consume())
        assertEquals(SelectedPathDiagnosticPublication.Change(), consume())

        // API 26+ onAvailable then capabilities, links, blocked callback.
        paths.available("cell", null, false, emptyList(), linksKnown = false, validationKnown = false)
        assertNull(paths.capabilities("cell", 4, true))
        assertEquals(SelectedPathDiagnosticPublication.Change(), consume())
        paths.dns("cell", listOf("private"), NetworkSelection.LinkPath("cell", setOf("default")))
        assertEquals(SelectedPathDiagnosticPublication.Change(1, 22, 20), consume())
        assertNull(paths.blocked("cell", false)) // no policy transition
        assertEquals(SelectedPathDiagnosticPublication.Change(blocked = 21), consume())
        repeat(10) {
            assertNull(paths.capabilities("cell", 4, true))
            assertNull(paths.blocked("cell", false))
            assertEquals(SelectedPathDiagnosticPublication.Change(), consume())
        }
        assertEquals(20, paths.capabilities("cell", 4, false)) // existing transition code unchanged
        assertEquals(SelectedPathDiagnosticPublication.Change(validation = 21), consume())
    }

    @Test fun blockedCallbackBeforeLinksIsCapturedAndNoMissingCallbackIsInvented() {
        val paths = NetworkSelection<String>()
        val diagnostics = SelectedPathDiagnosticPublication()
        fun consume() = diagnostics.observe(paths.diagnosticSnapshot(paths.best()))
        paths.available("wifi", null, false, emptyList(), linksKnown = false, validationKnown = false)
        assertNull(paths.capabilities("wifi", 0, false))
        assertNull(paths.blocked("wifi", false))
        paths.dns("wifi", listOf("private"), NetworkSelection.LinkPath("wifi", setOf("default")))
        assertEquals(SelectedPathDiagnosticPublication.Change(1, 11, 11), consume())
        val old = paths.best()
        assertEquals(11, paths.blocked("wifi", true))
        assertNull(paths.diagnosticSnapshot(old)) // superseded snapshot, not unknown network
        assertEquals(SelectedPathDiagnosticPublication.Change(), diagnostics.observe(null))
        assertEquals(SelectedPathDiagnosticPublication.Change(0), consume())

        // Fallback and recovery: even unchanged states must describe a new path.
        paths.available("cell", 4, false, listOf("private"), validationKnown = false)
        assertEquals(SelectedPathDiagnosticPublication.Change(1, 20, 20), consume())
        paths.capabilities("cell", 4, false, validationKnown = true)
        assertEquals(SelectedPathDiagnosticPublication.Change(validation = 21), consume())
        paths.blocked("wifi", false)
        assertEquals(SelectedPathDiagnosticPublication.Change(validation = 11, blocked = 11), consume())
    }

    @Test fun knownSnapshotDoesNotChangeProbeEpochOrResetPolicy() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val diagnostics = SelectedPathDiagnosticPublication()
        paths.available("cell", 4, false, listOf("private"), validationKnown = false)
        val before = paths.best()
        publication.accept(before)
        diagnostics.observe(paths.diagnosticSnapshot(before))
        paths.capabilities("cell", 4, false, validationKnown = true)
        paths.blocked("cell", false)
        val current = paths.best()
        assertSame(before, current)
        assertTrue(paths.isProbePath(before))
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(current))
        assertEquals(SelectedPathDiagnosticPublication.Change(validation = 21, blocked = 21),
            diagnostics.observe(paths.diagnosticSnapshot(current)))
    }

    @Test fun diagnosticCodesRecordOnlySelectedPathTransitions() {
        val paths = NetworkSelection<String>()
        paths.available("cell", 4, true, listOf("private-dns"))
        assertEquals(2, paths.pathType(paths.best()))
        paths.available("wifi", 0, true, listOf("private-dns"))
        val wifi = paths.best()
        assertEquals(1, paths.pathType(wifi))
        assertNull(paths.capabilities("wifi", 0, true))
        assertEquals(10, paths.capabilities("wifi", 0, false))
        assertEquals(2, paths.pathType(paths.best()))
        assertEquals(0, paths.pathType(wifi)) // stale snapshots are unknown
        assertEquals(11, paths.capabilities("wifi", 0, true))
        assertEquals(11, paths.blocked("wifi", true))
        assertNull(paths.blocked("wifi", true))
        assertEquals(2, paths.pathType(paths.best()))
        assertEquals(10, paths.blocked("wifi", false))
        assertNull(paths.blocked("wifi", false))
        paths.available("ethernet", 1, false, emptyList())
        assertNull(paths.capabilities("ethernet", 1, false))
        paths.lost("wifi")
        paths.capabilities("ethernet", 1, true)
        assertEquals(3, paths.pathType(paths.best()))
        paths.lost("ethernet")
        paths.lost("cell")
        assertEquals(0, paths.pathType(paths.best()))
    }

    @Test fun recoveryDurationIsMonotonicBoundedAndDoesNotInventStartupLoss() {
        val recovery = com.github.kr328.clash.service.clash.module.NetworkRecoveryDiagnostics()
        assertNull(recovery.observe(false, 100))
        assertNull(recovery.observe(true, 200))
        assertNull(recovery.observe(false, 300))
        assertNull(recovery.observe(false, 1300))
        assertEquals(2, recovery.observe(true, 2800))
        assertNull(recovery.observe(true, 3000))
        assertNull(recovery.observe(false, 5000))
        assertEquals(999, recovery.observe(true, 2_000_000))
    }

    @Test fun positiveRecoveryAndUnblockAreOrderIndependentWithoutRevivingBlockedPath() {
        // Capability/link and blocked-status callbacks are independent.
        // Keep the hard block until explicit unblock, regardless of whether
        // the positive recovery notification arrived before or after it.
        for (recoverBeforeUnblock in listOf(false, true)) {
            for (recovery in listOf("validation", "transport", "route")) {
                val paths = NetworkSelection<String>()
                val publication = NetworkPublication<String>()
                val wifi = NetworkSelection.LinkPath("wifi", setOf("ipv4|gw"))
                paths.available("wifi", 0, true, listOf("w"), path = wifi)
                paths.available("cell", 4, true, listOf("c"))
                val original = paths.best()
                publication.accept(original)
                paths.losing("wifi")
                paths.blocked("wifi", true)
                when (recovery) {
                    "validation" -> paths.capabilities("wifi", 0, false)
                    "transport" -> paths.capabilities("wifi", null, true)
                    "route" -> paths.dns("wifi", listOf("w"), wifi.copy(defaultRoutes = emptySet()))
                }

                fun recover() {
                    when (recovery) {
                        "validation", "transport" -> paths.capabilities("wifi", 0, true)
                        "route" -> paths.dns("wifi", listOf("w"), wifi)
                    }
                }

                if (recoverBeforeUnblock) {
                    recover()
                    assertEquals("blocked wifi still cannot supply DNS", listOf("c"), paths.best().dns)
                    assertFalse(paths.isProbePath(original))
                }
                paths.blocked("wifi", false)
                if (!recoverBeforeUnblock) {
                    assertEquals("cell", paths.best().network)
                    recover()
                }
                val selected = paths.best()
                assertEquals("recovery=$recovery order=$recoverBeforeUnblock", "wifi", selected.network)
                assertEquals(listOf("w"), selected.dns)
                assertFalse(paths.isProbePath(original))
                assertTrue(paths.isProbePath(selected))
                assertTrue(publication.accept(selected).resetConnections)
            }
        }
    }

    @Test fun unblockAloneDoesNotEraseLosingWithoutRecoveryEvidence() {
        val paths = NetworkSelection<String>()
        paths.available("wifi", 0, true, listOf("w"))
        val original = paths.best()
        paths.available("cell", 4, true, listOf("c"))
        paths.losing("wifi")
        paths.blocked("wifi", true)
        paths.capabilities("wifi", 0, true) // unchanged snapshot
        paths.dns("wifi", listOf("new-dns")) // not actual route recovery
        paths.blocked("wifi", false)
        assertEquals("cell", paths.best().network)
        assertFalse(paths.isProbePath(original))
        paths.lost("cell")
        assertFalse(paths.isProbePath(paths.best()))
    }

    @Test fun soleIpv4LeaseReplacementOnSameHandleInvalidatesExactlyOnce() {
        val v4 = InetAddress.getByAddress(ByteArray(4))
        val v6 = InetAddress.getByAddress(ByteArray(16))
        val first = InetAddress.getByAddress(byteArrayOf(10, 0, 0, 1))
        val second = InetAddress.getByAddress(byteArrayOf(10, 0, 0, 2))
        val local = InetAddress.getByAddress(byteArrayOf(169.toByte(), 254.toByte(), 0, 1))
        assertNull(soleIpv4Source(emptyList(), sequenceOf(first)))
        assertNull(soleIpv4Source(listOf(v4, v6), sequenceOf(first)))
        assertNull(soleIpv4Source(listOf(v6), sequenceOf(first)))
        assertNull(soleIpv4Source(listOf(v4), sequenceOf(first, second)))
        assertNull(soleIpv4Source(listOf(v4), sequenceOf(local, v4, v6)))
        fun link(address: InetAddress) = NetworkSelection.LinkPath("same", setOf("ipv4|gateway"),
            soleSource = soleIpv4Source(listOf(v4), sequenceOf(local, address, v6)))
        for (priority in listOf(0, 4)) {
            val paths = NetworkSelection<String>()
            val publication = NetworkPublication<String>()
            paths.available("path", priority, true, listOf("dns"), path = link(first))
            val old = paths.best()
            publication.accept(old)
            paths.dns("path", old.dns, link(second))
            assertFalse(paths.isProbePath(old))
            assertEquals(NetworkPublication.Change(true, true, false), publication.accept(paths.best()))
            paths.dns("path", old.dns, link(second))
            assertFalse(publication.accept(paths.best()).resetConnections)
            paths.dns("path", old.dns, link(second).copy(soleSource = null))
            assertFalse(publication.accept(paths.best()).resetConnections)
        }
    }

    @Test fun ipv4RenewalCanPassThroughAnAmbiguousAddressSnapshot() {
        val v4 = InetAddress.getByAddress(ByteArray(4))
        val first = InetAddress.getByAddress(byteArrayOf(10, 0, 0, 1))
        val second = InetAddress.getByAddress(byteArrayOf(10, 0, 0, 2))
        fun link(vararg addresses: InetAddress) = NetworkSelection.LinkPath("wlan0", setOf("ipv4|gw"),
            soleSource = soleIpv4Source(listOf(v4), addresses.asSequence()))

        for (transition in listOf(link(), link(first, second))) {
            val paths = NetworkSelection<String>()
            val publication = NetworkPublication<String>()
            paths.available("wifi", 0, true, listOf("dns"), path = link(first))
            val original = paths.best()
            publication.accept(original)

            var previousProbe = original
            for (snapshot in listOf(transition, transition, link(first), link(first), transition)) {
                paths.dns("wifi", original.dns, snapshot)
                val current = paths.best()
                if (snapshot.soleSource != null && previousProbe === original) {
                    assertFalse(paths.isProbePath(previousProbe))
                    assertTrue(paths.isProbePath(current))
                } else {
                    assertSame(previousProbe, current)
                }
                assertFalse(publication.accept(current).resetConnections)
                previousProbe = current
            }
            paths.dns("wifi", original.dns, link(second))
            assertFalse(paths.isProbePath(original))
            assertEquals(NetworkPublication.Change(true, true, false), publication.accept(paths.best()))
            paths.dns("wifi", original.dns, link(second))
            assertFalse(publication.accept(paths.best()).resetConnections)

            // Losing the default route retires the comparison baseline.
            paths.dns("wifi", original.dns, link().copy(defaultRoutes = emptySet()))
            publication.accept(paths.best())
            paths.dns("wifi", original.dns, link())
            publication.accept(paths.best())
            paths.dns("wifi", original.dns, link(first))
            assertFalse(publication.accept(paths.best()).resetConnections)
        }
    }

    @Test fun firstUniqueIpv4SourceRefreshesFailedProbeWithoutClosingConnections() {
        val v4 = InetAddress.getByAddress(ByteArray(4))
        val address = InetAddress.getByAddress(byteArrayOf(192.toByte(), 0, 2, 1))
        val pending = NetworkSelection.LinkPath("cell", setOf("ipv4|gw"))
        val ready = pending.copy(soleSource = soleIpv4Source(listOf(v4), sequenceOf(address)))
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        paths.available("cell", 4, true, listOf("dns"), path = pending)
        val beforeLease = paths.best()
        publication.accept(beforeLease)
        paths.dns("cell", beforeLease.dns, ready)
        val afterLease = paths.best()
        assertFalse(paths.isProbePath(beforeLease))
        assertTrue(paths.isProbePath(afterLease))
        assertEquals(beforeLease.generation, afterLease.generation)
        assertEquals(NetworkPublication.Change(false, false, false), publication.accept(afterLease))
        repeat(10) {
            paths.dns("cell", afterLease.dns, ready)
            assertSame(afterLease, paths.best())
        }
    }

    @Test fun losingWifiCanRecoverThroughValidationWithoutNewAvailability() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        paths.available("wifi", 0, true, listOf("w"))
        paths.available("cell", 4, true, listOf("c"))
        val old = paths.best()
        publication.accept(old)
        paths.losing("wifi")
        assertEquals("cell", paths.best().network)
        assertTrue(publication.accept(paths.best()).resetConnections)
        // Equivalent callbacks and DNS churn are not recovery proof.
        paths.capabilities("wifi", 0, true)
        paths.dns("wifi", listOf("w2"))
        assertEquals("cell", paths.best().network)
        assertFalse(publication.accept(paths.best()).resetConnections)
        paths.capabilities("wifi", 0, false)
        paths.capabilities("wifi", 0, true)
        val recovered = paths.best()
        assertEquals("wifi", recovered.network)
        assertEquals(listOf("w2"), recovered.dns)
        assertFalse(paths.isProbePath(old))
        assertTrue(paths.isProbePath(recovered))
        assertTrue(publication.accept(recovered).resetConnections)
    }

    @Test fun losingCellularCanRecoverFromKnownRouteLossOrTransportSuspension() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val link = NetworkSelection.LinkPath("cell", setOf("ipv6|gw"))
        paths.available("cell", 4, true, listOf("d"), path = link)
        val initial = paths.best()
        publication.accept(initial)
        paths.losing("cell")
        assertFalse(paths.isProbePath(paths.best()))
        paths.dns("cell", listOf("d"), link.copy(defaultRoutes = emptySet()))
        assertNull(paths.best().network)
        paths.dns("cell", listOf("d"), link)
        val restored = paths.best()
        assertTrue(paths.isProbePath(restored))
        assertFalse(paths.isProbePath(initial))
        assertTrue(publication.accept(restored).resetConnections)

        paths.losing("cell")
        paths.capabilities("cell", null, true)
        assertNull(paths.best().network)
        paths.capabilities("cell", 4, true)
        val resumed = paths.best()
        assertFalse(paths.isProbePath(restored))
        assertTrue(paths.isProbePath(resumed))
        assertTrue(publication.accept(resumed).resetConnections)
    }

    @Test fun combinedHandoffDispatchesOnlyOneNativeResolverReset() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val calls = mutableListOf<String>()
        fun publish() {
            val choice = paths.best()
            publication.accept(choice).notifyNative(
                dns = { reset -> calls.add("dns:${choice.dns.joinToString()}:$reset") },
                path = { calls.add("path") },
            )
        }
        paths.available("wifi", 0, true, listOf("wifi-dns"))
        publish()
        paths.dns("wifi", listOf("wifi-new-dns"))
        publish()
        paths.available("cell", 4, true, listOf("cell-dns"))
        publish() // non-selected network
        paths.lost("wifi")
        publish() // DNS and path changed; only one synchronous native call
        paths.lost("cell")
        publish() // path loss and empty DNS must be applied together
        paths.available("cell", 4, true, emptyList())
        publish() // path-only transition must still reset connections
        publish() // equivalent notification must perform no native work
        assertEquals(listOf(
            "dns:wifi-dns:false", "dns:wifi-new-dns:false",
            "dns:cell-dns:true", "dns::true", "path",
        ), calls)
    }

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

    @Test fun legacyAvailabilityWithMissingCapabilitiesStillObservesKnownRouterLoss() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val wifi = NetworkSelection.LinkPath("wlan0", setOf("ipv4|gw"))
        val cell = NetworkSelection.LinkPath("rmnet0", setOf("ipv6|gw"))
        paths.available("wifi", 0, true, listOf("wifi-dns"), path = wifi)
        paths.available("cell", 4, true, listOf("cell-dns"), path = cell)
        val old = paths.best()
        publication.accept(old)

        // On API 21–25 the two synchronous legacy snapshots can race:
        // capabilities may be absent, while LinkProperties already shows
        // a router removal. The missing capabilities alone prove nothing.
        paths.available("wifi", null, false, emptyList(), linksKnown = false)
        assertSame(old, paths.best())
        paths.available("wifi", null, false, emptyList(), path = wifi.copy(defaultRoutes = emptySet()))
        val fallback = paths.best()
        assertEquals("cell", fallback.network)
        assertEquals(listOf("cell-dns"), fallback.dns)
        assertFalse(paths.isProbePath(old))
        assertTrue(publication.accept(fallback).resetConnections)

        paths.available("wifi", null, false, listOf("wifi-dns"), path = wifi)
        val recovered = paths.best()
        assertEquals("wifi", recovered.network)
        assertTrue(paths.isProbePath(recovered))
        assertFalse(paths.isProbePath(old))
        assertFalse(paths.isProbePath(fallback))
        assertTrue(publication.accept(recovered).resetConnections)
        assertFalse(publication.accept(paths.best()).resetConnections)
    }

    @Test fun legacyKnownIneligibleCapabilitiesAreNotAMissingSnapshot() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val wifiPath = NetworkSelection.LinkPath("wifi", setOf("default"))
        val cellPath = NetworkSelection.LinkPath("cell", setOf("default"))
        paths.available("wifi", 0, true, listOf("wifi-dns"), path = wifiPath)
        paths.available("cell", 4, true, listOf("cell-dns"), path = cellPath)
        val original = paths.best()
        publication.accept(original)

        // A missing legacy capabilities lookup is unknown, not loss.
        paths.available("wifi", null, false, emptyList(), linksKnown = false, capabilitiesKnown = false)
        assertSame(original, paths.best())
        // A successful lookup with explicit disqualification is different
        // even if it still has the old LinkProperties/default router.
        paths.available("wifi", null, true, listOf("wifi-dns"), path = wifiPath, capabilitiesKnown = true)
        val fallback = paths.best()
        assertEquals("cell", fallback.network)
        assertEquals(listOf("cell-dns"), fallback.dns)
        assertFalse(paths.isProbePath(original))
        assertTrue(publication.accept(fallback).resetConnections)

        paths.available("wifi", null, false, emptyList(), linksKnown = false, capabilitiesKnown = false)
        assertSame(fallback, paths.best())
        paths.capabilities("wifi", 0, true)
        assertEquals("wifi", paths.best().network)
        assertFalse(paths.isProbePath(original))
        assertTrue(publication.accept(paths.best()).resetConnections)
        assertFalse(publication.accept(paths.best()).resetConnections)
    }

    @Test fun positiveValidationRefreshesOldMeasurementsWithoutClosingConnections() {
        for (priority in listOf(0, 4)) {
            val paths = NetworkSelection<String>()
            val publication = NetworkPublication<String>()
            paths.available("only-network", priority, false, listOf("dns"))
            val original = paths.best()
            publication.accept(original)
            assertTrue(paths.isProbePath(original)) // validation is preference only

            paths.capabilities("only-network", priority, true)
            val recovered = paths.best()
            assertFalse(paths.isProbePath(original))
            assertTrue(paths.isProbePath(recovered))
            assertEquals(original.generation, recovered.generation)
            assertEquals(NetworkPublication.Change(false, false, false), publication.accept(recovered))
            repeat(10) {
                paths.capabilities("only-network", priority, true)
                assertSame(recovered, paths.best())
            }

            // A validation-negative callback alone doesn't prove physical loss.
            paths.capabilities("only-network", priority, false)
            assertSame(recovered, paths.best())
            assertTrue(paths.isProbePath(recovered))
        }
    }

    @Test fun publicationSnapshotPairsDnsAndDiagnosticBeforeNextCallback() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        paths.available("wifi", 0, true, listOf("old-dns"))
        val first = paths.observation()
        publication.accept(first.choice)
        assertEquals(1, first.diagnostic!!.type)
        assertEquals(2, first.diagnostic!!.validation)
        paths.dns("wifi", listOf("new-dns"))
        paths.capabilities("wifi", 0, false)

        val next = paths.observation()
        assertEquals(first.choice.generation, next.choice.generation)
        assertNotEquals(first.choice.probeEpoch, next.choice.probeEpoch)
        assertEquals(listOf("old-dns"), first.choice.dns)
        assertEquals(2, first.diagnostic!!.validation)
        assertNull(paths.diagnosticSnapshot(first.choice))
        assertEquals(0, paths.pathType(first.choice))
        assertEquals(listOf("new-dns"), next.choice.dns)
        assertEquals(1, next.diagnostic!!.validation)
        assertEquals(NetworkPublication.Change(false, false, true), publication.accept(next.choice))
    }

    @Test fun repeatedProbeAndEquivalentCallbacksReuseSnapshotWithoutReset() {
        val paths = NetworkSelection<String>()
        val publication = NetworkPublication<String>()
        val wifi = NetworkSelection.LinkPath("wlan0", setOf("ipv4|gw"))
        val cellular = NetworkSelection.LinkPath("rmnet0", setOf("ipv6|gw"))
        paths.available("wifi", 0, true, listOf("wifi-dns"), path = wifi)
        paths.available("cell", 4, true, listOf("cell-dns"), path = cellular)
        val chosen = paths.best()
        publication.accept(chosen)
        repeat(100) {
            paths.capabilities("wifi", 0, true)
            paths.dns("wifi", listOf("wifi-dns"), wifi.copy())
            paths.blocked("wifi", false)
            paths.capabilities("cell", 4, it % 2 == 0)
            paths.dns("cell", listOf("cell-dns"), cellular.copy())
            assertSame(chosen, paths.best())
            assertTrue(paths.isProbePath(chosen))
            assertEquals(NetworkPublication.Change(false, false, false), publication.accept(paths.best()))
        }

        paths.dns("wifi", listOf("changed"), wifi)
        val dnsChanged = paths.best()
        assertNotSame(chosen, dnsChanged)
        assertSame(dnsChanged, paths.best())
        assertFalse(paths.isProbePath(chosen))
        assertEquals(NetworkPublication.Change(false, false, true), publication.accept(dnsChanged))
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

    @Test fun addingSecondDefaultRouteInvalidatesOnlyProbesOnce() {
        val dualStack = NetworkSelection.LinkPath("cell0", setOf("ipv4|gw", "ipv6|gw"))
        for (first in dualStack.defaultRoutes) {
            val paths = NetworkSelection<String>()
            val publication = NetworkPublication<String>()
            paths.available("cell", 4, true, listOf("dns"), path = dualStack.copy(defaultRoutes = setOf(first)))
            val singleStack = paths.best()
            publication.accept(singleStack)

            paths.dns("cell", singleStack.dns, dualStack)
            val current = paths.best()
            assertFalse(paths.isProbePath(singleStack))
            assertTrue(paths.isProbePath(current))
            assertEquals(NetworkPublication.Change(false, false, false), publication.accept(current))

            paths.dns("cell", current.dns, dualStack.copy())
            assertSame(current, paths.best())
            assertTrue(paths.isProbePath(current))
        }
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
