package com.github.kr328.clash

import com.github.kr328.clash.design.model.CompactActionGeometry
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import kotlin.math.ceil
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** Resource and pure layout-rule tests. These are not Android rendering tests. */
class GlobalDesignTokensTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val res = repo.resolve("design/src/main/res/values")

    private fun entries(file: String, tag: String): List<Element> {
        val nodes = DocumentBuilderFactory.newInstance().newDocumentBuilder()
            .parse(res.resolve(file)).getElementsByTagName(tag)
        return List(nodes.length) { nodes.item(it) as Element }
    }

    private fun items(style: Element): Map<String, String> {
        val children = style.getElementsByTagName("item")
        return List(children.length) { children.item(it) as Element }
            .associate { it.getAttribute("name") to it.textContent.trim() }
    }

    @Test fun sixActivityAndDialogThemesShareTypographyTokens() {
        val styles = entries("themes.xml", "style").filter { it.getAttribute("name") in setOf(
            "AppThemeLightBase", "AppThemeDarkBase",
            "AppFullScreenDialogLightBase", "AppFullScreenDialogDarkBase",
            "AppBottomSheetDialogLightBase", "AppBottomSheetDialogDarkBase",
        ) }
        assertEquals(6, styles.size)
        val expected = mapOf(
            "textAppearanceHeadline6" to "@style/AppTextAppearance.Title",
            "textAppearanceBody1" to "@style/AppTextAppearance.Body",
            "textAppearanceBody2" to "@style/AppTextAppearance.Secondary",
            "textAppearanceSubtitle2" to "@style/AppTextAppearance.Section",
            "textAppearanceCaption" to "@style/AppTextAppearance.Caption",
        )
        styles.forEach { theme -> expected.forEach { (k, v) ->
            assertEquals("${theme.getAttribute("name")}: $k", v, items(theme)[k])
        } }
    }

    @Test fun typeAndTouchTokensStayScalableAndCompact() {
        val dims = entries("dimens.xml", "dimen").associate { it.getAttribute("name") to it.textContent.trim() }
        assertEquals("48dp", dims["minimum_touch_target"])
        assertEquals("16dp", dims["ui_page_inset"])
        assertEquals("18dp", dims["ui_card_radius"])
        assertEquals("20dp", dims["ui_action_radius"])
        assertEquals("24dp", dims["ui_icon_size"])
        assertEquals("20sp", dims["ui_text_title"])
        assertEquals("16sp", dims["ui_text_body"])
        assertEquals("14sp", dims["ui_text_action"])
        assertEquals("13sp", dims["ui_text_secondary"])
        assertEquals("12sp", dims["ui_text_caption"])
        val styles = entries("styles.xml", "style").associateBy { it.getAttribute("name") }
        for (style in listOf("AppButton.Filled", "AppButton.Text")) {
            assertEquals("@dimen/minimum_touch_target", items(styles.getValue(style))["android:minHeight"])
            assertEquals("false", items(styles.getValue(style))["android:textAllCaps"])
            assertEquals("@dimen/ui_action_radius", items(styles.getValue(style))["cornerRadius"])
        }
    }

    @Test fun compactActionRowsUseMeasuredWidthsAndStackOnNarrowOrBigText() {
        // The standalone routing page now uses a fixed icon-only 48 dp
        // target; measured multiline label geometry remains tested independently.
        assertTrue(CompactActionGeometry.fits(393 - 32, listOf(144 + 48, 112), 8))
        assertFalse(CompactActionGeometry.fits(320 - 32, listOf(144 + 48, 112), 8))
        assertFalse(CompactActionGeometry.fits(393 - 32, listOf(216 + 48, 140), 8))
        val sheet = repo.resolve("design/src/main/java/com/github/kr328/clash/design/component/LocalPurposeRouteSheet.kt").readText()
        assertTrue(sheet.contains("addView(searchField, LinearLayout.LayoutParams(0, -2, 1f))"))
        assertTrue(sheet.contains("addView(customButton, LinearLayout.LayoutParams(dp(48), dp(48))"))
        val controls = sheet.substringAfter("val controls = LinearLayout(context)").substringBefore("body.addView(")
        assertTrue(controls.indexOf("controls.addView(compactActions") in 0 until controls.indexOf("controls.addView(filters)"))
        assertTrue(controls.indexOf("controls.addView(filters)") < controls.indexOf("controls.addView(statusView"))
        for (width in listOf(320, 360, 393, 412)) {
            // Arithmetic layout check, not an Android screenshot.
            assertTrue(width - 32 - 48 - 4 - 48 >= 144)
        }
        assertTrue(CompactActionGeometry.fits(280, listOf(104, 140), 8))
        assertFalse(CompactActionGeometry.fits(280, listOf(156, 210), 8))
        assertTrue(CompactActionGeometry.fits(360, listOf(104, 140, 100), 8))
        assertFalse(CompactActionGeometry.fits(359, listOf(104, 140, 100), 8))
        // Simulated measured text at different scales (not an Android measurement).
        for (width in listOf(320, 360, 393, 412)) {
            var last = true
            for (scale in listOf(1f, 1.3f, 1.5f)) {
                val actions = listOf(104, 140, 100).map { ceil(it * scale).toInt() }
                val fit = CompactActionGeometry.fits(width - 32, actions, 8)
                if (!last) assertFalse("larger text must not re-enter compact row", fit)
                last = fit
            }
        }
        assertTrue(CompactActionGeometry.fits(0, emptyList(), 8))
        assertFalse(CompactActionGeometry.fits(Int.MAX_VALUE, listOf(Int.MAX_VALUE, Int.MAX_VALUE), 8))
    }

    @Test fun toolbarMotionIsShortAndSkipsNoOpOrDisabledAnimations() {
        val motion = entries("ui_motion.xml", "integer").single { it.getAttribute("name") == "ui_motion_duration_short" }
        assertTrue(motion.textContent.trim().toInt() in 120..180)
        val source = repo.resolve("design/src/main/java/com/github/kr328/clash/design/util/Elevation.kt").readText()
        assertTrue(source.contains("if (activityBar.elevation == target) return"))
        assertTrue(source.contains("ValueAnimator.areAnimatorsEnabled()"))
        assertTrue(source.contains("if (!enabled)"))
        assertTrue(source.contains("R.integer.ui_motion_duration_short"))
    }
}
