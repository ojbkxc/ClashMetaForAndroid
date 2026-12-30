package com.github.kr328.clash.core

import android.os.SystemClock
import com.github.kr328.clash.core.rust.RustEngineRuntime

internal object RustTraffic {
    private var lastTime: Long? = null
    private var last = 0L to 0L

    @Synchronized fun reset() {
        lastTime = null
        last = 0L to 0L
    }

    fun total(): Long = pack(RustEngineRuntime.trafficTotals())

    // The first-screen scoped read must not turn an invalid native counter
    // into a real zero direction through the legacy packing clamp.
    internal fun checkedHomeTotal(sample: Pair<Long, Long>): Long? =
        sample.takeIf { it.first >= 0L && it.second >= 0L }?.let(::pack)

    @Synchronized fun now(): Long = sample(RustEngineRuntime.trafficTotals(), SystemClock.elapsedRealtime())

    /** Compare cumulative counters from the same engine session, using a monotonic clock. */
    @Synchronized internal fun sample(next: Pair<Long, Long>, time: Long): Long {
        val previous = lastTime
        if (previous != null && time <= previous) return 0L
        val value = if (previous != null) {
            val dt = time - previous
            fun rate(new: Long, old: Long) = ((new - old).coerceAtLeast(0) * (1000.0 / dt)).toLong()
            pack(rate(next.first, last.first) to rate(next.second, last.second))
        } else 0L
        lastTime = time
        last = next
        return value
    }

    // Traffic's existing 2x32-bit unit-tagged IPC representation (bridge_helper.c).
    internal fun pack(sample: Pair<Long, Long>): Long {
        fun word(n: Long): Long {
            val tag = when {
                n > 1042L * 1024 * 1024 -> 3
                n > 1024 * 1024 -> 2
                n > 1024 -> 1
                else -> 0
            }
            val payload = if (tag == 0) n else (n * (100.0 / (1L shl (10 * tag)))).toLong()
            return (tag.toLong() shl 30) or payload.coerceIn(0, 0x3fffffffL)
        }
        return (word(sample.first) shl 32) or word(sample.second)
    }
}
