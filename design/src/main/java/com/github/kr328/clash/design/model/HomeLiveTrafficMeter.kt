package com.github.kr328.clash.design.model

import com.github.kr328.clash.core.util.trafficDownload
import com.github.kr328.clash.core.util.trafficUpload

/**
 * Fixed home meter presentation. A confirmed idle session has no live traffic;
 * an unconfirmed/racing read remains unknown, never a fabricated measurement.
 * The surrounding row's size/visibility is independent of these values.
 */
internal class HomeLiveTrafficMeter {
    enum class Phase { Unknown, Idle, Active }
    data class Display(val uploaded:String,val downloaded:String)
    private var phase=Phase.Unknown
    private var packed:Long?=null
    private var renderedValue:Long?=null
    private var rendered=Display("—","—")
    fun phase(next:Phase):Display {
        if(phase!=next){phase=next;packed=null}
        return display()
    }
    /** The caller supplies only its current epoch's accepted sample. */
    fun sample(value:Long?):Display {
        packed=value.takeIf{phase==Phase.Active}
        return display()
    }
    private fun display():Display {
        val value=when(phase){
            Phase.Unknown->null
            Phase.Idle->0L
            Phase.Active->packed
        }
        if(value==renderedValue)return rendered
        renderedValue=value
        rendered=Display(value?.trafficUpload()?:"—",value?.trafficDownload()?:"—")
        return rendered
    }
    companion object {
        fun phase(loaded:Boolean,running:Boolean,hasActiveProfile:Boolean,
                  targetRunning:Boolean?,toggleRequested:Boolean):Phase=when {
            !loaded||!hasActiveProfile||targetRunning!=null||toggleRequested->Phase.Unknown
            running->Phase.Active
            else->Phase.Idle
        }
    }
}
