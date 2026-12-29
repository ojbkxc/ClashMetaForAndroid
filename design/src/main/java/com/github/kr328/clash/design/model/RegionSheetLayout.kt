package com.github.kr328.clash.design.model

/** Both calculations consume measured available width, never display size. */
object RegionSheetLayout {
    fun needsDisclosure(contentWidth: Int, rowInnerWidth: Int, visibleTrailingWidth: Int): Boolean =
        rowInnerWidth > 0 && contentWidth > (rowInnerWidth - visibleTrailingWidth).coerceAtLeast(0)

    /** Allow long labels to wrap rather than narrowing below a useful reading width. */
    fun columns(contentWidthDp: Float, fontScale: Float): Int {
        val cellWidth = 120f * fontScale.coerceAtLeast(1f)
        val gap = 8f
        return ((contentWidthDp + gap) / (cellWidth + gap)).toInt().coerceIn(1, 4)
    }
}
