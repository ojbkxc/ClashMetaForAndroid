package com.github.kr328.clash.design.model

/** Pixel-only geometry for adaptive layouts, independent of Android measurement. */
object LayoutGeometry {
    data class HorizontalGutters(val start: Int, val end: Int)

    /** Keep the normal page padding on phones and center the readable column on wider windows. */
    fun readableGutters(width: Int, maximumWidth: Int, baseStart: Int, baseEnd: Int): HorizontalGutters {
        val extra = (width.coerceAtLeast(0) - maximumWidth.coerceAtLeast(1)).coerceAtLeast(0)
        return HorizontalGutters(baseStart + extra / 2, baseEnd + extra - extra / 2)
    }

    /** Limit a scrolling control area so the node list keeps usable space in short windows. */
    fun proxyControlsLimit(availableHeight: Int, preferredListHeight: Int): Int {
        val available = availableHeight.coerceAtLeast(0)
        val reserve = minOf(available / 2, preferredListHeight.coerceAtLeast(0))
        return available - reserve
    }
}
