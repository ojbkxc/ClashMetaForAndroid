package com.github.kr328.clash

import com.github.kr328.clash.design.model.NetworkSettingsAvailability
import org.junit.Assert.*
import org.junit.Test

class NetworkSettingsAvailabilityTest {
    @Test fun newInstallDefaultsToLocalCoreOnly() {
        assertFalse(NetworkSettingsAvailability.TUN_DEFAULT)
    }

    @Test fun disablingTunLocksItsOptionsEvenIfAppRulesAreSaved() {
        for (running in listOf(false, true)) {
            val s = NetworkSettingsAvailability(false, running, true)
            assertEquals(!running, s.tunEditable)
            assertFalse(s.tunOptionsEditable)
            assertFalse(s.appListEditable)
            assertFalse(s.appListNeedsRestart)
        }
    }

    @Test fun appListOnlyEditsWhenTunAndFilteringAreEnabled() {
        for (running in listOf(false, true)) {
            val all = NetworkSettingsAvailability(true, running, false)
            assertFalse(all.appListEditable)
            val filtered = NetworkSettingsAvailability(true, running, true)
            assertTrue(filtered.appListEditable)
            assertEquals(running, filtered.appListNeedsRestart)
            assertEquals(!running, filtered.tunOptionsEditable)
        }
    }
}
