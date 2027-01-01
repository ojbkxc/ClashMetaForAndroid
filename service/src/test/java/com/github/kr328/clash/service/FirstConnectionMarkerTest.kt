package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class FirstConnectionMarkerTest {
    @Rule @JvmField val tmp = TemporaryFolder()
    @Test fun freshOnceAcrossInstances() {
        val f = File(tmp.root, "attempted")
        assertTrue(FirstConnectionMarker(f) { true }.claim())
        assertFalse(FirstConnectionMarker(f) { true }.claim())
    }
    @Test fun manualOrUpgradeNeverClaims() {
        val f = File(tmp.root, "attempted")
        assertFalse(FirstConnectionMarker(f) { false }.claim())
        FirstConnectionMarker(f) { true }.suppress()
        assertFalse(FirstConnectionMarker(f) { true }.claim())
        assertTrue(isFreshInstall(3, 3))
        assertFalse(isFreshInstall(3, 4))
        assertFalse(isFreshInstall(0, 0))
    }
    @Test fun simultaneousRequestsOnlyOneToken() {
        val f = File(tmp.root, "attempted")
        val gate = CountDownLatch(1)
        val count = AtomicInteger()
        val threads = List(8) { thread { gate.await(); if (FirstConnectionMarker(f) { true }.claim()) count.incrementAndGet() } }
        gate.countDown()
        threads.forEach { it.join() }
        assertEquals(1, count.get())
    }
    @Test fun malformedStorageFailsClosed() {
        assertFalse(FirstConnectionMarker(File(tmp.newFile(), "attempted")) { true }.claim())
    }
}
