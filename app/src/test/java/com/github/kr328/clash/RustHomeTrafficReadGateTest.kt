package com.github.kr328.clash

import com.github.kr328.clash.remote.Resource
import com.github.kr328.clash.service.RUST_HOME_TRAFFIC_UNAVAILABLE
import org.junit.Assert.*
import org.junit.Test

class RustHomeTrafficReadGateTest {
    private val firstOwner = "same".toCharArray()
    private val replacementOwner = firstOwner.copyOf()
    private val gate = RustHomeTrafficReadGate<Any>()

    @Test fun hiddenUntilVerifiedGenerationAndExactBoundOwner() {
        assertNull(gate.begin("profile", 1, firstOwner))
        assertFalse(gate.confirm("profile", 1, null, firstOwner))
        assertFalse(gate.confirm("profile", 1, 0, firstOwner))
        assertFalse(gate.confirm("profile", 1, 1, null))
        assertTrue(gate.confirm("profile", 1, 1, firstOwner))
        assertNotNull(gate.begin("profile", 1, firstOwner))
        assertNull(gate.begin("profile", 1, replacementOwner))
        assertNull(gate.begin("different", 1, firstOwner))
        assertNull(gate.begin("profile", 2, firstOwner))
    }

    @Test fun repeatedSameScopePreservesReadAndAnyNewScopeRetiresIt() {
        assertTrue(gate.confirm("profile", 1, 7, firstOwner))
        val old = gate.begin("profile", 1, firstOwner)!!
        assertFalse(gate.confirm("profile", 1, 7, firstOwner))
        assertTrue(gate.accepts(old, "profile", 1, firstOwner))
        assertTrue(gate.confirm("profile", 1, 8, firstOwner))
        assertFalse(gate.accepts(old, "profile", 1, firstOwner))
        val second = gate.begin("profile", 1, firstOwner)!!
        assertTrue(gate.confirm("profile", 2, 8, replacementOwner))
        assertFalse(gate.accepts(second, "profile", 1, firstOwner))
        val third = gate.begin("profile", 2, replacementOwner)!!
        assertTrue(gate.confirm(null, 2, null, null))
        assertFalse(gate.accepts(third, "profile", 2, replacementOwner))
    }

    @Test fun currentBindingNeverReturnsRetiredResourceAndChecksReferenceIdentity() {
        val resource = Resource<Any>()
        assertNull(resource.currentOrNull())
        resource.set(firstOwner)
        assertSame(firstOwner, resource.currentOrNull())
        resource.set(replacementOwner)
        assertFalse(resource.isCurrent(firstOwner))
        assertSame(replacementOwner, resource.currentOrNull())
        resource.reset(firstOwner)
        assertSame(replacementOwner, resource.currentOrNull())
        resource.reset(replacementOwner)
        assertNull(resource.currentOrNull())
    }

    @Test fun onlyUnavailableIsUnknownAndSignedPackedWordsRemainValid() {
        assertNull(gate.display(null))
        assertEquals(0L, gate.display(0L))
        assertTrue(gate.available(0L))
        assertFalse(gate.available(null))
        assertFalse(gate.available(RUST_HOME_TRAFFIC_UNAVAILABLE))
        assertNull(gate.display(RUST_HOME_TRAFFIC_UNAVAILABLE))
        assertEquals(14L, gate.display(14))
        assertEquals(14L shl 32, gate.display(14L shl 32))
        assertEquals((0x80000064L shl 32) or 1L, gate.display((0x80000064L shl 32) or 1L))
    }

    @Test fun missedReadyStatusRecoversAfterMonotonicBackoffWithoutSteadyZeroReads() {
        assertFalse(gate.confirm("profile", 1, null, null))
        assertNull(gate.beginReconcile("other", 1, firstOwner, 0))
        val first = gate.beginReconcile("profile", 1, firstOwner, 0)!!
        assertNull(gate.beginReconcile("profile", 1, firstOwner, 100))
        assertFalse(gate.finishReconcile(first, "profile", 1, firstOwner, null))
        assertNull(gate.beginReconcile("profile", 1, firstOwner, 2999))
        val retry = gate.beginReconcile("profile", 1, firstOwner, 3000)!!
        assertTrue(gate.finishReconcile(retry, "profile", 1, firstOwner, 7))
        assertNotNull(gate.begin("profile", 1, firstOwner))
        assertTrue(gate.available(0L))
        assertEquals(0L, gate.display(0L))
        assertNull(gate.beginReconcile("profile", 1, firstOwner, 9000))
    }

    @Test fun replacementOwnerNeedsFreshStatusAndLateReconciliationCannotReopen() {
        gate.confirm("profile", 1, 7, firstOwner)
        val old = gate.begin("profile", 1, firstOwner)!!
        val attempt = gate.beginReconcile("profile", 1, replacementOwner, 10)!!
        assertFalse(gate.accepts(old, "profile", 1, firstOwner))
        assertFalse(gate.finishReconcile(attempt, "profile", 1, firstOwner, 7))
        assertNull(gate.beginReconcile("profile", 1, replacementOwner, 3009))
        val retry = gate.beginReconcile("profile", 1, replacementOwner, 3010)!!
        assertTrue(gate.finishReconcile(retry, "profile", 1, replacementOwner, 8))
        assertNotNull(gate.begin("profile", 1, replacementOwner))
        assertFalse(gate.finishReconcile(attempt, "profile", 1, replacementOwner, 7))
        assertFalse(gate.accepts(old, "profile", 1, replacementOwner))
    }

    @Test fun unavailableRetiresOnlyExactTicketAndSuccessReconcilesNextTick() {
        gate.confirm("profile", 1, 7, firstOwner)
        val old = gate.begin("profile", 1, firstOwner)!!
        gate.retire(old)
        assertNull(gate.begin("profile", 1, firstOwner))
        val attempt = gate.beginReconcile("profile", 1, firstOwner, 0)!!
        assertTrue(gate.finishReconcile(attempt, "profile", 1, firstOwner, 8))
        val fresh = gate.begin("profile", 1, firstOwner)!!
        gate.retire(old)
        assertTrue(gate.accepts(fresh, "profile", 1, firstOwner))
        gate.retire(fresh)
        assertNull(gate.beginReconcile("profile", 1, firstOwner, 2999))
        val second = gate.beginReconcile("profile", 1, firstOwner, 3000)!!
        gate.confirm(null, 2, null, null)
        assertFalse(gate.finishReconcile(second, "profile", 2, firstOwner, 9))
        assertNull(gate.beginReconcile("profile", 2, firstOwner, 6000))
    }

    @Test fun statusConfirmationSupersedesInflightAndClockRegressionDoesNotRetry() {
        gate.confirm("profile", 1, null, firstOwner)
        val attempt = gate.beginReconcile("profile", 1, firstOwner, 4000)!!
        assertTrue(gate.confirm("profile", 1, 8, firstOwner))
        assertFalse(gate.finishReconcile(attempt, "profile", 1, firstOwner, 7))
        val valid = gate.begin("profile", 1, firstOwner)!!
        gate.retire(valid)
        assertNull(gate.beginReconcile("profile", 1, firstOwner, 3999))
        assertNull(gate.beginReconcile("profile", 1, firstOwner, 6999))
        assertNotNull(gate.beginReconcile("profile", 1, firstOwner, 7000))
    }


    @Test fun vanishedBindingCannotResurrectEvenInsideBackoff() {
        gate.confirm("profile", 1, null, firstOwner)
        val attempt = gate.beginReconcile("profile", 1, firstOwner, 0)!!
        assertTrue(gate.finishReconcile(attempt, "profile", 1, firstOwner, 7))
        val old = gate.begin("profile", 1, firstOwner)!!
        assertNull(gate.beginReconcile("profile", 1, null, 1))
        assertNull(gate.begin("profile", 1, firstOwner))
        assertFalse(gate.accepts(old, "profile", 1, firstOwner))
        assertNull(gate.beginReconcile("profile", 1, firstOwner, 2999))
        assertNotNull(gate.beginReconcile("profile", 1, firstOwner, 3000))
    }

}
