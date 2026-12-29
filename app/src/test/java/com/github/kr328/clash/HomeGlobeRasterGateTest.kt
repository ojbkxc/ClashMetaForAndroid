package com.github.kr328.clash
import com.github.kr328.clash.design.model.HomeGlobeRasterGate
import org.junit.Assert.*
import org.junit.Test

class HomeGlobeRasterGateTest {
    private fun key(lon:Double,run:Boolean=true,size:Int=264)=HomeGlobeRasterGate.Key(size,20.0,lon,run)
    @Test fun unchangedCameraDoesNotRepaintAndCompletionIsOneShot(){
        val g=HomeGlobeRasterGate(); val a=key(128.0)
        assertTrue(g.update(a));assertNull(g.begin(false))
        val t=g.begin(true)!!
        assertFalse(g.update(a));assertNull(g.begin(true))
        assertTrue(g.finish(t,true));assertFalse(g.finish(t,true));assertNull(g.begin(true))
    }
    @Test fun switchesAndCancelAndDetachRejectOldSameKeyAndLateResults(){
        val g=HomeGlobeRasterGate();val a=key(128.0);val b=key(-103.0)
        g.update(a);val ta=g.begin(true)!!
        g.update(b);val tb=g.begin(true)!!
        assertFalse(g.finish(ta,true));g.cancelPending()
        val fresh=g.begin(true)!!
        assertFalse(g.finish(tb,true));assertTrue(g.finish(fresh,true))
        g.update(null);g.update(b);val replacement=g.begin(true)!!
        assertFalse(g.finish(fresh,true));assertTrue(g.finish(replacement,true))
    }
    @Test fun invisibleCompletionRejectedAndOnlyVisibleRebuildCanRetry(){
        val g=HomeGlobeRasterGate();g.update(key(128.0))
        val old=g.begin(true)!!
        assertFalse(g.finish(old,false));assertNull(g.begin(false))
        val fresh=g.begin(true)!!
        assertFalse(g.finish(old,true));assertTrue(g.finish(fresh,true))
        g.update(key(128.0,run=false));assertNotNull(g.begin(true))
    }
}
