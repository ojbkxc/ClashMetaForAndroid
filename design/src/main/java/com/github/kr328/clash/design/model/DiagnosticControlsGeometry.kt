package com.github.kr328.clash.design.model

/** Equal-width actions are side-by-side only when both labels fit their real measured space. */
object DiagnosticControlsGeometry {
    fun stackActions(availableWidthPx: Int, firstRequiredPx: Int, secondRequiredPx: Int, gapPx: Int): Boolean {
        if (availableWidthPx <= 0) return false
        val widest = maxOf(firstRequiredPx, secondRequiredPx).coerceAtLeast(0).toLong()
        return widest * 2L + gapPx.coerceAtLeast(0) > availableWidthPx.toLong()
    }
}
