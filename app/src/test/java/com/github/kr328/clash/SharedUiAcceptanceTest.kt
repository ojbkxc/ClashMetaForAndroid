package com.github.kr328.clash

import com.github.kr328.clash.design.model.LayoutGeometry
import com.github.kr328.clash.design.model.RouteGrid
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

/**
 * Pure layout-model and resource checks, not Android instrumentation or screenshot
 * comparisons. The real-device acceptance matrix remains a separate review gate.
 */
class SharedUiAcceptanceTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val res = repo.resolve("design/src/main/res")
    private val android = "http://schemas.android.com/apk/res/android"
    private fun elements(file: File, tag: String): List<Element> {
        val nodes = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(file).getElementsByTagName(tag)
        return (0 until nodes.length).map { nodes.item(it) as Element }
    }
    private fun values(file: String, tag: String): Map<String, String> =
        elements(res.resolve("values/$file"), tag).associate { it.getAttribute("name") to it.textContent.trim() }

    private val dims by lazy { values("dimens.xml", "dimen") }
    private fun dp(value: String, depth: Int = 0): Float {
        require(depth < 8) { "dimension reference cycle" }
        return if (value.startsWith("@dimen/")) dp(dims.getValue(value.substringAfter('/')), depth + 1)
        else value.removeSuffix("dp").toFloat()
    }
    private fun byId(layout: String, id: String) =
        elements(res.resolve("layout/$layout"), "*").single { it.getAttributeNS(android, "id") == "@+id/$id" }

    @Test fun commonCardAndSheetTokensStayWithinDesignRange() {
        for (name in listOf("large_action_card_radius", "dialog_corner_radius", "form_corner_radius", "proxy_card_radius")) {
            assertTrue(name, dp(dims.getValue(name)) in 16f..20f)
        }
        assertEquals(0f, dp(dims.getValue("large_action_card_elevation")), .01f)
        assertEquals(48f, dp(dims.getValue("minimum_touch_target")), .01f)
        assertTrue(dp(dims.getValue("tab_layout_height")) >= 48f)
        assertTrue(dp(dims.getValue("dialog_padding")) in 16f..20f)
        assertTrue(dp(dims.getValue("logcat_padding_horizontal")) in 16f..20f)
    }

    @Test fun compactEditorIconsKeepRealAccessibleTouchBounds() {
        for (layout in listOf("adapter_editable_text_map.xml", "adapter_editable_text_list.xml")) {
            val delete = byId(layout, "delete_view")
            val width = dp(delete.getAttributeNS(android, "layout_width"))
            val height = dp(delete.getAttributeNS(android, "layout_height"))
            val padding = dp(delete.getAttributeNS(android, "padding"))
            assertTrue(layout, width >= 48f && height >= 48f)
            assertEquals(24f, width - padding * 2, .01f)
            assertEquals(24f, height - padding * 2, .01f)
            assertEquals("true", delete.getAttributeNS(android, "focusable"))
            assertEquals("true", delete.getAttributeNS(android, "clickable"))
            assertEquals("@string/delete", delete.getAttributeNS(android, "contentDescription"))
        }
        assertTrue(dp(byId("component_action_text_field.xml", "action_view")
            .getAttributeNS(android, "minHeight")) >= 48f)
    }

    @Test fun actualLightAndDarkSemanticColorsRemainReadableOnAllNeutralSurfaces() {
        val colors = values("colors.xml", "color")
        fun lum(hex: String): Double {
            require(hex.matches(Regex("#[0-9a-fA-F]{6}")))
            val parts = listOf(1, 3, 5).map { start ->
                val c = hex.substring(start, start + 2).toInt(16) / 255.0
                if (c <= .04045) c / 12.92 else ((c + .055) / 1.055).pow(2.4)
            }
            return .2126 * parts[0] + .7152 * parts[1] + .0722 * parts[2]
        }
        fun contrast(a: String, b: String): Double {
            val first = lum(colors.getValue(a))
            val second = lum(colors.getValue(b))
            return (max(first, second) + .05) / (min(first, second) + .05)
        }
        for (mode in listOf("light", "dark")) {
            for (surface in listOf("background", "surface", "subtle_pill")) {
                for (name in listOf("text_primary", "text_secondary", "status_success", "status_warning", "status_error")) {
                    val key = "color_${mode}_$name"
                    val against = "color_${mode}_$surface"
                    assertTrue("$key on $against", contrast(key, against) >= 4.5)
                }
                assertTrue("field outline/$mode/$surface",
                    contrast("color_${mode}_field_outline", "color_${mode}_$surface") >= 3.0)
            }
        }
    }

    @Test fun smallPhoneAndLargeTextModelMatrixNeverProducesOneOrFourColumns() {
        val widths = listOf(320, 360, 393, 412)
        val scales = listOf(1f, 1.3f, 1.5f)
        // Cover 8, 12, 16 and 20dp margins per side, including the narrowest
        // measured usable grid area. This is a model input matrix, not a claim
        // that every screen uses the same physical padding.
        for (width in widths) for (scale in scales) for (margin in listOf(8, 12, 16, 20)) {
            val available = (width - margin * 2).toFloat()
            val gutters = LayoutGeometry.readableGutters(width, 600, 20, 20)
            assertEquals(LayoutGeometry.HorizontalGutters(20, 20), gutters)
            assertTrue("home body $width dp", width - gutters.start - gutters.end >= 280)
            assertEquals("default at $width/$scale/$margin", 2, RouteGrid.columns(2, available, scale))
            val columns = RouteGrid.columns(3, available, scale)
            assertTrue("gesture at $width/$scale/$margin", columns in 2..3)
            assertTrue("touch target at $width/$scale/$margin", available / columns >= 48)
            assertTrue("larger text must not increase columns",
                columns <= RouteGrid.columns(3, available, 1f))
        }
        assertEquals(3, RouteGrid.columns(3, 412f - 40f, 1f))
        assertEquals(2, RouteGrid.columns(3, 320f - 16f, 1.5f))
        // Responsive fallback must not silently replace the saved preference.
        assertEquals(3, RouteGrid.preferred(3))
    }
}
