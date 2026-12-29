package com.github.kr328.clash

import com.github.kr328.clash.design.model.NetworkSettingsAvailability
import org.junit.Assert.*
import org.junit.Test

class NetworkSettingsAvailabilityTest {
    @Test fun advancedTunOptionsRemainEditableOnlyWhileDisconnected() {
        assertTrue(NetworkSettingsAvailability(false, false).tunOptionsEditable)
        assertFalse(NetworkSettingsAvailability(true, true).tunOptionsEditable)
    }

    @Test fun appRoutingEditorAlwaysAvailable() {
        for (running in listOf(false, true)) {
            val all = NetworkSettingsAvailability(running, false)
            assertTrue(all.appListEditable)
            assertEquals(running, all.appListNeedsRestart)
            val filtered = NetworkSettingsAvailability(running, true)
            assertTrue(filtered.appListEditable)
            assertEquals(running, filtered.appListNeedsRestart)
            assertEquals(!running, filtered.tunOptionsEditable)
        }
    }
}
