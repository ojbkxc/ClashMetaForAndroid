package com.github.kr328.clash.design.model

/** Use the window width, not display size, and leave room for the page title. */
object ProfileManagementLayout {
    fun useCompactAdd(availableWidthDp: Float, fontScale: Float): Boolean {
        if (!availableWidthDp.isFinite() || !fontScale.isFinite() || fontScale <= 0f) return true
        return availableWidthDp < 340f * fontScale.coerceAtLeast(1f)
    }
}
