package com.github.kr328.clash.design.model

/** Display-only geometry; keep an actual measurement intact even in a very narrow card. */
object RouteCardLayout {
    fun stackLatency(width: Float, latencyWidth: Float, reserved: Float, titleSize: Float): Boolean =
        latencyWidth > 0f && width - latencyWidth - reserved < titleSize * 4.5f

    // Titles never share width with latency; move the badge to its own footer line only
    // when the protocol/secondary detail would otherwise be unintelligible.
    fun stackFooterLatency(width: Float, latencyWidth: Float, gap: Float, subtitleSize: Float): Boolean =
        latencyWidth > 0f && width - latencyWidth - gap < subtitleSize * 3f

    fun horizontalPadding(width: Float, preferred: Float): Float =
        preferred.coerceAtLeast(0f).coerceAtMost(width.coerceAtLeast(0f) * .12f)

    fun latencyScale(width: Float, padding: Float, textWidth: Float): Float =
        if (textWidth <= 0f) 1f else ((width - 2 * padding).coerceAtLeast(0f) / textWidth)
            .coerceAtMost(1f)
}
