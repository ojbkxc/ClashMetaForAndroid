package com.github.kr328.clash.design.util

import android.view.View
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LayoutGeometry

/** Uses the measured window (including split-screen), not the physical display width. */
internal fun View.limitReadableWidth() {
    val normalStart = paddingStart
    val normalEnd = paddingEnd
    val maximum = resources.getDimensionPixelSize(R.dimen.readable_page_width)
    fun applyWidth() {
        if (width <= 0) return
        val insets = LayoutGeometry.readableGutters(width, maximum, normalStart, normalEnd)
        if (paddingStart != insets.start || paddingEnd != insets.end) {
            setPaddingRelative(insets.start, paddingTop, insets.end, paddingBottom)
        }
    }
    addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
        if (right - left != oldRight - oldLeft) applyWidth()
    }
    applyWidth()
}
