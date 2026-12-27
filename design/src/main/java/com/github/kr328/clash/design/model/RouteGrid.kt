package com.github.kr328.clash.design.model

/** Two user choices. Never mutate the preference just because the current pane is narrow. */
object RouteGrid {
    fun preferred(stored: Int) = if (stored == 3) 3 else 2

    fun columns(requested: Int, usableWidthDp: Float, fontScale: Float): Int =
        if (preferred(requested) == 3 && usableWidthDp >= 3f * 98f * fontScale.coerceAtLeast(1f)) 3 else 2

    // Classify one intentional outward/inward pinch. No toggling on touch jitter.
    fun pinch(initialSpan: Float, span: Float): Int? = when {
        initialSpan <= 0f || span <= 0f -> null
        span >= initialSpan * 1.22f -> 3
        span <= initialSpan * .82f -> 2
        else -> null
    }
}
