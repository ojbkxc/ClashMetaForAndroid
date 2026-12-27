package com.github.kr328.clash.log

/** One writer's bounded flush policy, based only on a monotonic elapsed clock. */
internal class LogFlushWindow(private val maxLines: Int = 32, private val maxMillis: Long = 500L) {
    private var buffered = 0
    private var deadline = 0L

    val pending: Boolean get() = buffered > 0

    fun appended(now: Long) {
        if (buffered++ == 0) deadline = now + maxMillis
    }

    fun due(now: Long): Boolean = pending && (buffered >= maxLines || now >= deadline)

    fun remaining(now: Long): Long = if (pending) (deadline - now).coerceAtLeast(0L) else maxMillis

    fun flushed() {
        buffered = 0
        deadline = 0L
    }
}
