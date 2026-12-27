package com.github.kr328.clash

import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.design.model.HomeModeControl
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import java.util.Locale
import org.junit.Assert.*
import org.junit.Test

class HomeModeControlTest {
    @Test fun currentActualModeRemainsSelectedButCannotDispatchAgain() {
        val selected = HomeModeControl(running = true, pending = false, selected = true)
        assertTrue(selected.selected)
        assertFalse(selected.canSwitch)
        val other = HomeModeControl(running = true, pending = false, selected = false)
        assertFalse(other.selected)
        assertTrue(other.canSwitch)
    }

    @Test fun pendingSwitchLocksBothControlsAndPreservesActualSelectedState() {
        assertTrue(HomeModeControl(true, true, true).selected)
        assertFalse(HomeModeControl(true, true, true).canSwitch)
        assertFalse(HomeModeControl(true, true, false).canSwitch)
    }

    @Test fun disconnectedNeverDispatchesAnotherMode() {
        assertFalse(HomeModeControl(false, false, false).canSwitch)
    }
    @Test fun titleSwitchesOnlyConfirmedRuleAndGlobalAndLocksDuringReadback() {
        val rule = TunnelState.Mode.Rule
        val global = TunnelState.Mode.Global
        assertEquals(global, HomeModeControl.nextMode(rule, true, false))
        assertEquals(rule, HomeModeControl.nextMode(global, true, false))
        for (mode in listOf(rule, global, TunnelState.Mode.Direct, TunnelState.Mode.Script, null)) {
            assertNull(HomeModeControl.nextMode(mode, false, false))
            assertNull(HomeModeControl.nextMode(mode, true, true))
        }
        assertNull(HomeModeControl.nextMode(TunnelState.Mode.Direct, true, false))
        assertNull(HomeModeControl.nextMode(TunnelState.Mode.Script, true, false))
        assertNull(HomeModeControl.nextMode(null, true, false))
    }

    @Test fun allowanceUsesTrueBinaryUnitsAndNoRedundantFraction() {
        assertEquals("220 GiB", HomeAllowanceFormat.bytes(220L shl 30, Locale.US))
        assertEquals("1.5 GiB", HomeAllowanceFormat.bytes(1536L shl 20, Locale.US))
        assertEquals("1,5 GiB", HomeAllowanceFormat.bytes(1536L shl 20, Locale.GERMANY))
        assertEquals("1 TiB", HomeAllowanceFormat.bytes(1L shl 40, Locale.US))
        assertEquals("0 B", HomeAllowanceFormat.bytes(-1L, Locale.US))
    }
}
