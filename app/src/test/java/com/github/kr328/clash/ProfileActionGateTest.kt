package com.github.kr328.clash

import com.github.kr328.clash.design.ProfileActionGate
import org.junit.Assert.assertEquals
import org.junit.Test

class ProfileActionGateTest {
    @Test fun repeatedTapsWhileEditorOrSaveIsOpenAreIgnored() {
        val gate = ProfileActionGate()
        var requests = 0
        repeat(3) { gate.offer { requests++; true } }
        assertEquals(1, requests)
        gate.ready()
        gate.offer { requests++; true }
        assertEquals(2, requests)
    }

    @Test fun failedEnqueueDoesNotLeavePickerLocked() {
        val gate = ProfileActionGate()
        var retries = 0
        gate.offer { false }
        gate.offer { retries++; true }
        assertEquals(1, retries)
    }
}
