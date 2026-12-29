package com.github.kr328.clash

import com.github.kr328.clash.design.model.DiagnosticControlsGeometry
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element
import kotlin.math.ceil

class PeripheralLayoutGeometryTest {
    @Test fun diagnosticActionsUseEqualColumnsOnlyWhenBothLabelsFit() {
        assertFalse(DiagnosticControlsGeometry.stackActions(280, 136, 80, 8))
        assertTrue(DiagnosticControlsGeometry.stackActions(280, 137, 80, 8))
        assertTrue(DiagnosticControlsGeometry.stackActions(280, 80, 137, 8))
        assertFalse(DiagnosticControlsGeometry.stackActions(0, 137, 80, 8))
        assertTrue(DiagnosticControlsGeometry.stackActions(280, Int.MAX_VALUE, 80, 8))
    }

    @Test fun measuredLabelGrowthAtSupportedWidthsNeverCompressesType() {
        // Synthetic measured text widths (not a device rendering). Both labels
        // include their fixed 24dp horizontal button padding and gap is 8dp.
        for (width in listOf(320, 360, 393, 412)) {
            val available = width - 40
            for (scale in listOf(1f, 1.3f, 1.5f)) {
                val short = ceil(64 * scale).toInt() + 24
                val long = ceil(132 * scale).toInt() + 24
                val stack = DiagnosticControlsGeometry.stackActions(available, long, short, 8)
                if (!stack) {
                    assertTrue("$width at $scale", long <= (available - 8) / 2)
                    assertTrue("$width at $scale", short <= (available - 8) / 2)
                }
                if (scale == 1.5f) assertTrue("$width at $scale", stack)
            }
        }
        assertFalse(DiagnosticControlsGeometry.stackActions(560, 156, 88, 8))
    }

    @Test fun shortWindowControlsScrollSeparatelyFromLogLists() {
        val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
        val factory = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val ns = "http://schemas.android.com/apk/res/android"
        val layouts = repo.resolve("design/src/main/res/layout")
        for (name in listOf("design_logcat", "design_logs")) {
            val doc = factory.newDocumentBuilder().parse(layouts.resolve("$name.xml"))
            val elements = doc.getElementsByTagName("*")
            val views = (0 until elements.length).map { elements.item(it) as Element }
            val controls = views.single { it.tagName.endsWith(".ProxyControlsScrollView") }
            val list = views.single { it.getAttributeNS(ns, "id") == "@+id/recycler_list" }
            // List remains independently measured and recycled, not inside the scrolling controls.
            assertFalse(generateSequence(list.parentNode) { it.parentNode }.any { it == controls })
            val listSection = list.parentNode as Element
            assertEquals("1", listSection.getAttributeNS(ns, "layout_weight"))
            assertEquals("0dp", listSection.getAttributeNS(ns, "layout_height"))
        }
    }
}
