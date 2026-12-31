package com.github.kr328.clash

import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.model.AppScopeLabels
import com.github.kr328.clash.design.model.NetworkSettingsAvailability
import com.github.kr328.clash.service.model.AccessControlMode
import org.junit.Assert.*
import org.junit.Test

class NetworkSettingsAvailabilityTest {
    @Test fun advancedTunOptionsRemainEditableOnlyWhileDisconnected() {
        assertTrue(NetworkSettingsAvailability(false, false).tunOptionsEditable)
        assertFalse(NetworkSettingsAvailability(true, true).tunOptionsEditable)
    }

    @Test fun routingModeNamesMatchTheEffectOfSelectingApps() {
        val expected = mapOf(
            AccessControlMode.AcceptAll to (DesignR.string.allow_all_apps to DesignR.string.nested_apps_all),
            AccessControlMode.AcceptSelected to (DesignR.string.allow_selected_apps to DesignR.string.nested_apps_include),
            AccessControlMode.DenySelected to (DesignR.string.deny_selected_apps to DesignR.string.nested_apps_exclude),
        )
        for (mode in AccessControlMode.values()) {
            assertEquals(expected.getValue(mode), AppScopeLabels.title(mode) to AppScopeLabels.hint(mode))
        }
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
