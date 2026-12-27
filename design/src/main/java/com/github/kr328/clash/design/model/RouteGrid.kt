package com.github.kr328.clash.design.model

/** Two user choices. Never mutate the preference just because the current pane is narrow. */
object RouteGrid {
    fun preferred(stored: Int) = if (stored == 3) 3 else 2

    fun columns(requested: Int, usableWidthDp: Float, fontScale: Float): Int =
        if (preferred(requested) == 3 && usableWidthDp >= 3f * 98f * fontScale.coerceAtLeast(1f)) 3 else 2

    // Spread to enlarge cards (two columns); pinch inward to shrink cards (three).
    // No toggling on touch jitter or an invalid measurement.
    fun pinch(initialSpan: Float, span: Float): Int? = when {
        !initialSpan.isFinite() || !span.isFinite() || initialSpan <= 0f || span <= 0f -> null
        span >= initialSpan * 1.22f -> 2
        span <= initialSpan * .82f -> 3
        else -> null
    }

    /** Apply at most one change per two-finger gesture; a new gesture can reverse it. */
    class PinchGesture {
        private var initialSpan: Float? = null

        fun begin(span: Float) {
            initialSpan = span.takeIf { it.isFinite() && it > 0f }
        }

        fun move(span: Float): Int? {
            val initial = initialSpan ?: return null
            val columns = pinch(initial, span) ?: return null
            end()
            return columns
        }

        fun end() {
            initialSpan = null
        }
    }
}
