package com.github.kr328.clash.design.model

/** Presentation-only geometry. Keep a measured trailing control intact; if the
 * remaining primary area is too narrow, give the labels a complete row. */
object HomeSummaryGeometry {
    data class Arrangement(val stacked: Boolean, val primaryWidth: Int, val inlineGap: Int)

    fun arrange(available: Int, trailing: Int, minimumPrimary: Int, gap: Int): Arrangement {
        val width = available.coerceAtLeast(0)
        val tail = trailing.coerceIn(0, width)
        if (tail == 0) return Arrangement(false, width, 0)
        val space = gap.coerceAtLeast(0)
        val remaining = (width - tail - space).coerceAtLeast(0)
        return if (remaining < minimumPrimary.coerceAtLeast(0))
            Arrangement(true, width, 0)
        else Arrangement(false, remaining, space)
    }
}
