package com.github.kr328.clash

/** Prefer inline paste but never squeeze the token input below a readable width.
 * Does not store input or touch Android clipboard/UI state. */
internal object SubscriptionSheetLayout {
    // Center the same readable canvas used on the ordinary app pages;
    // independent of keyboard height, split-screen or landscape.
    fun horizontalInsetDp(availableWidthDp: Float): Float =
        if (!availableWidthDp.isFinite() || availableWidthDp <= 0f) 20f
        else 20f + ((availableWidthDp - 600f).coerceAtLeast(0f) / 2f)

    fun stackSecondary(availableWidthDp: Float, fontScale: Float): Boolean =
        !availableWidthDp.isFinite() || !fontScale.isFinite() || fontScale <= 0f ||
            availableWidthDp < 300f * fontScale.coerceAtLeast(1f)

    fun stackPaste(availableWidthDp: Float, pasteWidthDp: Float, fontScale: Float): Boolean {
        if (!availableWidthDp.isFinite() || !pasteWidthDp.isFinite() || !fontScale.isFinite() ||
            availableWidthDp <= 0f || pasteWidthDp < 0f || fontScale <= 0f) return true
        val minFieldWidth = 180f * fontScale.coerceAtLeast(1f)
        return availableWidthDp - pasteWidthDp - 6f < minFieldWidth
    }
}
