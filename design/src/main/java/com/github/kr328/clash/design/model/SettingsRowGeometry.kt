package com.github.kr328.clash.design.model

/** Layout policy for a text label and dynamic accessory (e.g. selected node).
 * Keep both readable within the 600dp content cap and support large system fonts.
 * [combinedTextDp] is measured in the current scaled typefaces, excluding margins,
 * outer gutter, icon and disclosure chevron.
 */
object SettingsRowGeometry {
    fun stackAccessory(windowWidthDp: Int, fontScale: Float, combinedTextDp: Float): Boolean {
        val readable = windowWidthDp.coerceIn(0, 600)
        return readable <= 360 || fontScale >= 1.3f || combinedTextDp + 88f > readable
    }
}
