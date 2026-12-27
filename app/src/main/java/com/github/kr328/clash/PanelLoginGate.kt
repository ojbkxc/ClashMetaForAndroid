package com.github.kr328.clash

/** Main-thread-only generation for the verified page's latest credential candidate. */
internal class PanelLoginGate {
    private var generation = 0L
    fun next(): Long = ++generation
    fun invalidate() { generation++ }
    fun isLatest(ticket: Long): Boolean = ticket != 0L && ticket == generation
}
