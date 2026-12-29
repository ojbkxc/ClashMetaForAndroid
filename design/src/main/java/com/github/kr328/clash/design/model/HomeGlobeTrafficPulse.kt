package com.github.kr328.clash.design.model

/** Positive movement is a display cue for aggregate traffic, never a per-route
 * measurement. The first sample, reset, missing data, expired gap and decreases
 * provide no movement. Decode the packed native counter before comparing. */
class HomeGlobeTrafficPulse {
    data class Counters(val up: Long, val down: Long)
    private var last: Counters? = null
    private var lastAt = 0L

    fun clear() { last = null; lastAt = 0L }

    fun observe(value: Counters?, now: Long): Boolean {
        if (value == null || now <= 0 || value.up < 0 || value.down < 0) {
            clear()
            return false
        }
        val previous = last
        val at = lastAt
        if (previous != null && now <= at) {
            clear()
            return false
        }
        last = value
        lastAt = now
        return previous != null && now > at && now - at <= 2500L &&
            value.up >= previous.up && value.down >= previous.down &&
            (value.up > previous.up || value.down > previous.down)
    }
}
