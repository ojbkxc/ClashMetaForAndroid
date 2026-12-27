package com.github.kr328.clash

/** Prefer inline paste but never squeeze the token input below a readable width.
 * Does not store input or touch Android clipboard/UI state. */
internal object SubscriptionSheetLayout {
    fun stackSecondary(availableWidthDp: Float, fontScale: Float): Boolean =
        !availableWidthDp.isFinite() || !fontScale.isFinite() || fontScale <= 0f ||
            availableWidthDp < 260f * fontScale.coerceAtLeast(1f)

    fun stackPaste(availableWidthDp: Float, pasteWidthDp: Float, fontScale: Float): Boolean {
        if (!availableWidthDp.isFinite() || !pasteWidthDp.isFinite() || !fontScale.isFinite() ||
            availableWidthDp <= 0f || pasteWidthDp < 0f || fontScale <= 0f) return true
        val minFieldWidth = 180f * fontScale.coerceAtLeast(1f)
        return availableWidthDp - pasteWidthDp - 6f < minFieldWidth
    }
}
