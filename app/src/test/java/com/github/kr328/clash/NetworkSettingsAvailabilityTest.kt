package com.github.kr328.clash

import com.github.kr328.clash.design.model.NetworkSettingsAvailability
import org.junit.Assert.*
import org.junit.Test

class NetworkSettingsAvailabilityTest {
    @Test fun advancedTunOptionsRemainEditableOnlyWhileDisconnected() {
        assertTrue(NetworkSettingsAvailability(false, false).tunOptionsEditable)
        assertFalse(NetworkSettingsAvailability(true, true).tunOptionsEditable)
    }

    @Test fun appListOnlyEditsWhenFilteringIsEnabled() {
        for (running in listOf(false, true)) {
            val all = NetworkSettingsAvailability(running, false)
            assertFalse(all.appListEditable)
            assertFalse(all.appListNeedsRestart)
            val filtered = NetworkSettingsAvailability(running, true)
            assertTrue(filtered.appListEditable)
            assertEquals(running, filtered.appListNeedsRestart)
            assertEquals(!running, filtered.tunOptionsEditable)
        }
    }
}
