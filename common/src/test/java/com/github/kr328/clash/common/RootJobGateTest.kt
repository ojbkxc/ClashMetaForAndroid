package com.github.kr328.clash.common

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class RootJobGateTest {
    @Test fun timeoutReturnsFailureAndBlocksNewJobsWhileOldJobRetires() {
        val gate = RootJobGate()
        val entered = CountDownLatch(1)
        val finishJob = CountDownLatch(1)
        val retired = CountDownLatch(1)
        val finishRetirement = CountDownLatch(1)
        try {
            assertNull(gate.run(100, task = {
                entered.countDown()
                finishJob.await(5, TimeUnit.SECONDS)
                7
            }, retire = {
                retired.countDown()
                finishRetirement.await(5, TimeUnit.SECONDS)
            }))
            assertTrue(entered.await(1, TimeUnit.SECONDS))
            assertTrue(retired.await(1, TimeUnit.SECONDS))
            assertFalse(gate.available)
            assertNull(gate.run(1000, task = { fail("must not run replacement"); 0 }, retire = {}))
        } finally {
            finishJob.countDown()
            finishRetirement.countDown()
        }
    }

    @Test fun realResultIsReturnedAndHealthyShellIsNotRetired() {
        val gate = RootJobGate()
        val retired = AtomicBoolean(false)
        assertEquals(42, gate.run(1000, task = { 42 }, retire = { retired.set(true) }))
        assertTrue(gate.available)
        assertFalse(retired.get())
    }
}
