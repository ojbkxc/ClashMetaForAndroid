package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class ManualSelectionTest {
    @Test fun rejectedTapKeepsStoredSelectionAndProfileReplacementDoesNotReceiveIt() {
        val saved = mutableMapOf("one" to "previous", "two" to "its own")
        val write: (String) -> Unit = { saved[it] = "new" }
        assertFalse(rememberAcceptedSelection("one", { false }, { "one" }, write))
        assertTrue(rememberAcceptedSelection("one", { true }, { "two" }, write))
        assertEquals(mapOf("one" to "previous", "two" to "its own"), saved)
        assertTrue(rememberAcceptedSelection("one", { true }, { "one" }, write))
        assertEquals("new", saved["one"])
    }

    @Test fun noManualPatchCanStartAgainstAnUnloadedOrReplacedProfile() {
        assertTrue(canApplyManualSelection("one", "one", true))
        assertFalse(canApplyManualSelection("two", "one", true))
        assertFalse(canApplyManualSelection("one", "one", false))
        assertFalse(canApplyManualSelection("one", null, true))
        assertFalse(canApplyManualSelection(null, "one", true))
    }

    @Test fun persistenceFailureAfterCoreAcceptsMustPropagateNotPretendRejection() {
        var applied = false
        var writes = 0
        assertThrows(IllegalStateException::class.java) {
            rememberAcceptedSelection("one", {
                applied = true
                true
            }, { "one" }) {
                writes++
                error("fixture persistence failure")
            }
        }
        assertTrue(applied)
        assertEquals(1, writes)
    }
}
