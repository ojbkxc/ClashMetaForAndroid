package com.github.kr328.clash.design.model

import com.github.kr328.clash.design.model.HomeLiveTrafficMeter.Phase
import com.github.kr328.clash.design.model.HomeLiveTrafficMeter.Display
import org.junit.Assert.*
import org.junit.Test

class HomeLiveTrafficMeterTest {
    private val meter=HomeLiveTrafficMeter()
    private val unknown=Display("—","—")
    private val zero=Display("0 B","0 B")

    @Test fun loadingAndMissingSubscriptionAreUnknownButConfirmedIdleIsZero() {
        assertEquals(Phase.Unknown,HomeLiveTrafficMeter.phase(false,false,false,null,false))
        assertEquals(Phase.Unknown,HomeLiveTrafficMeter.phase(true,false,false,null,false))
        assertEquals(unknown,meter.phase(Phase.Unknown))
        assertEquals(Phase.Idle,HomeLiveTrafficMeter.phase(true,false,true,null,false))
        assertEquals(zero,meter.phase(Phase.Idle))
        assertEquals(zero,meter.sample(null))
        assertEquals(zero,meter.sample(91L)) // stale reading while not running
    }

    @Test fun verifiedZeroAndEitherDirectionRemainRealMeasurements() {
        assertEquals(unknown,meter.phase(Phase.Active))
        assertEquals(unknown,meter.sample(null))
        val measuredZero=meter.sample(0L)
        assertEquals(zero,measuredZero)
        assertSame(measuredZero,meter.sample(0L))
        assertSame(measuredZero,meter.phase(Phase.Active))
        assertEquals(Display("17 B","0 B"),meter.sample(17L shl 32))
        assertEquals(Display("0 B","31 B"),meter.sample(31L))
        assertEquals(Display("0 B","31 B"),meter.phase(Phase.Active))
        assertEquals(unknown,meter.sample(null)) // unavailable is never 0/0
    }

    @Test fun pendingAndProfileClearingCannotResurrectPriorScope() {
        meter.phase(Phase.Active)
        assertEquals(Display("22 B","11 B"),meter.sample((22L shl 32) or 11))
        assertEquals(Phase.Unknown,HomeLiveTrafficMeter.phase(true,true,true,false,false))
        assertEquals(unknown,meter.phase(Phase.Unknown))
        assertEquals(unknown,meter.sample(55L))
        assertEquals(zero,meter.phase(Phase.Idle))
        assertEquals(Phase.Unknown,HomeLiveTrafficMeter.phase(true,false,true,true,false))
        assertEquals(unknown,meter.phase(Phase.Unknown))
        assertEquals(unknown,meter.phase(Phase.Active))
        assertEquals(zero,meter.sample(0L))
        // Subscription replacement clears the measurement while the row stays visible.
        assertEquals(unknown,meter.sample(null))
        assertEquals(unknown,meter.phase(Phase.Active))
    }

    @Test fun preDispatchToggleIsUnknownWithoutAConnectedReceipt() {
        meter.phase(Phase.Active);meter.sample(9L)
        val next=HomeLiveTrafficMeter.phase(true,true,true,null,true)
        assertEquals(Phase.Unknown,next)
        assertEquals(unknown,meter.phase(next))
        assertEquals(unknown,meter.phase(Phase.Active))
    }
}
