package com.github.kr328.clash.service.clash.module

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class InitialSystemDnsGateTest {
    @Test fun waitsForOwnedPublication() = runBlocking {
        val selection = NetworkSelection<String>()
        val gate = InitialSystemDnsGate<String>(selection::isProbePath)
        val waiter = async(start = CoroutineStart.UNDISPATCHED) { gate.await(1000) }
        selection.available("wifi", 0, true, emptyList())
        gate.published(selection.best())
        assertFalse(waiter.isCompleted)
        selection.dns("wifi", listOf("192.0.2.53"))
        assertFalse(waiter.isCompleted)
        gate.published(selection.best())
        assertTrue(waiter.await())
    }

    @Test fun supersededPublicationDoesNotReleaseGate() = runBlocking {
        val selection = NetworkSelection<String>()
        val gate = InitialSystemDnsGate<String>(selection::isProbePath)
        selection.available("wifi", 0, true, listOf("192.0.2.53"))
        gate.published(selection.best())
        selection.lost("wifi")
        assertFalse(gate.await(20))
        selection.available("cell", 4, true, listOf("192.0.2.53"))
        gate.published(selection.best())
        assertTrue(gate.await(1000))
    }

    @Test fun emptyAndUnavailableDoNotRejectIndependentDns() = runBlocking {
        val selection = NetworkSelection<String>()
        val gate = InitialSystemDnsGate<String>(selection::isProbePath)
        selection.available("wifi", 0, true, emptyList())
        gate.published(selection.best())
        assertFalse(gate.await(20))
        val waiter = async(start = CoroutineStart.UNDISPATCHED) { gate.await(1000) }
        gate.unavailable()
        assertFalse(waiter.await())
        selection.dns("wifi", listOf("192.0.2.53"))
        gate.published(selection.best())
        assertFalse(gate.await(1000))
    }

    @Test fun cancellationDoesNotContinueConfiguration() = runBlocking {
        val gate = InitialSystemDnsGate<String> { true }
        var continued = false
        val waiter = async(start = CoroutineStart.UNDISPATCHED) { gate.await(1000); continued = true }
        waiter.cancelAndJoin()
        assertTrue(waiter.isCancelled)
        assertFalse(continued)
    }
}
