package com.github.kr328.clash.design.model

/** Display-only geometry; keep an actual measurement intact even in a very narrow card. */
object RouteCardLayout {
    // Visual values, in dp/sp; both the real Canvas view and deterministic
    // geometry checks use these metrics. A selected/failed/testing row never
    // changes these values.
    data class Style(
        val horizontalDp: Float,
        val verticalDp: Float,
        val titleSp: Float,
        val protocolSp: Float,
        val latencySp: Float,
        val gapDp: Float,
        val radiusDp: Float,
        val checkDp: Float,
        val checkGapDp: Float,
    )

    private val styles = arrayOf(
        Style(16f, 10f, 15f, 12f, 12f, 6f, 18f, 14f, 4f),
        Style(12f, 9f, 14f, 11.5f, 12f, 6f, 18f, 14f, 4f),
        Style(8f, 7f, 12.5f, 10.5f, 11f, 4f, 16f, 13f, 3f),
    )

    fun style(columns: Int): Style = styles[columns.coerceIn(1, 3) - 1]

    fun titleRows(fontScale: Float, supportsMultiline: Boolean): Int =
        if (supportsMultiline && fontScale >= 1.3f) 2 else 1

    // RecyclerView distributes integer pixels across six spans. Near a
    // boundary, one card can be a pixel or two wider than its neighbors; use
    // the narrowest actual row geometry when deciding whether all cards stack.
    fun uniformCardWidth(measuredWidth: Int, pageInnerWidth: Int, columns: Int): Int {
        if (pageInnerWidth <= 0 || columns !in 2..3) return measuredWidth
        val share = pageInnerWidth / columns
        // A parent still reporting its previous width during relayout is not
        // a reliable source; use the child until the next real layout.
        return if (share > 1 && measuredWidth in (share - 1)..(share + 2)) share - 1 else measuredWidth
    }

    fun stackLatency(width: Float, latencyWidth: Float, reserved: Float, titleSize: Float): Boolean =
        latencyWidth > 0f && width - latencyWidth - reserved < titleSize * 4.5f

    // Titles never share width with latency; move the badge to its own footer line only
    // when the protocol/secondary detail would otherwise be unintelligible.
    fun stackFooterLatency(width: Float, latencyWidth: Float, gap: Float, subtitleSize: Float): Boolean =
        latencyWidth > 0f && width - latencyWidth - gap < subtitleSize * 3f

    // Every card in the grid has the same footer geometry for a given width and
    // font. Unlike stackFooterLatency this uses representative label widths,
    // never a specific node's current measurement or status text.
    fun stackCompactFooter(width: Float, protocolWidth: Float, compactBadgeWidth: Float, gap: Float): Boolean =
        width < protocolWidth + compactBadgeWidth + gap

    // Preserve enough room for stock protocol labels. The view chooses an
    // alternate short status label rather than horizontally scaling digits.
    fun compactBadgeSlot(width: Float, actualBadge: Float, protocolWidth: Float, gap: Float, stacked: Boolean): Float =
        actualBadge.coerceAtLeast(0f).coerceAtMost(
            if (stacked) width.coerceAtLeast(0f)
            else (width - protocolWidth - gap).coerceAtLeast(0f)
        )

    fun horizontalPadding(width: Float, preferred: Float): Float =
        preferred.coerceAtLeast(0f).coerceAtMost(width.coerceAtLeast(0f) * .12f)

}
