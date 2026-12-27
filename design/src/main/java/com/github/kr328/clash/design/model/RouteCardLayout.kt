package com.github.kr328.clash.design.model

/** Display-only geometry; keep an actual measurement intact even in a very narrow card. */
object RouteCardLayout {
    fun stackLatency(width: Float, latencyWidth: Float, reserved: Float, titleSize: Float): Boolean =
        latencyWidth > 0f && width - latencyWidth - reserved < titleSize * 4.5f

    fun horizontalPadding(width: Float, preferred: Float): Float =
        preferred.coerceAtLeast(0f).coerceAtMost(width.coerceAtLeast(0f) * .12f)

    fun latencyScale(width: Float, padding: Float, textWidth: Float): Float =
        if (textWidth <= 0f) 1f else ((width - 2 * padding).coerceAtLeast(0f) / textWidth)
            .coerceAtMost(1f)
}
