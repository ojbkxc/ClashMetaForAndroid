package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteCardLayout
import com.github.kr328.clash.design.model.RouteCardTitle
import com.github.kr328.clash.design.model.RouteGrid
import com.github.kr328.clash.design.model.RouteCardPresentation
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

class ProxyUiGeometryTest {
    // Deterministic text estimate for the geometry matrix, not a real Android font renderer.
    private fun measure(s: String, size: Float): Float = s.codePoints().toArray().sumOf { cp ->
        when {
            cp > 127 && cp != '…'.code -> size.toDouble()
            cp == '…'.code -> size * .8
            cp == ' '.code -> size * .3
            else -> size * .57
        }
    }.toFloat()

    @Test fun narrowAndLargeFontCardMatrixKeepsSuffixProtocolAndReceiptSeparate() {
        for (window in listOf(320f, 360f, 393f, 412f)) {
            for (density in listOf(1f, 1.5f, 2.625f)) {
                for (font in listOf(1f, 1.3f, 1.5f)) {
                    for (requested in listOf(2, 3)) {
                        val pagePixels = (window * density).toInt() - 2 * (12f * density).toInt()
                        val columns = RouteGrid.columns(requested, pagePixels / density, font)
                        val style = RouteCardLayout.style(columns)
                        val floor = pagePixels / columns
                        val rows = RouteCardLayout.titleRows(font, supportsMultiline = true)
                        val compact = listOf("65534ms", "↗65534ms", "65534ms !",
                            "网站失败", "直测失败", "暂不可测", "测速中…")
                            .maxOf { measure(it, style.latencySp * font * density) } + 4f * density
                        val preferred = maxOf(compact, measure("65534ms · 网站失败", style.latencySp * font * density) + 4f * density)
                        val protocol = measure("AnyTLS", style.protocolSp * font * density)
                        val decisions = (floor - 1..floor + 2).map { measured ->
                            val uniform = RouteCardLayout.uniformCardWidth(measured, pagePixels, columns)
                            val inner = uniform - 2 * (4f + style.horizontalDp) * density
                            val titleWidth = inner - (style.checkDp + style.checkGapDp) * density
                            val one = RouteCardTitle.fit("高速美国洛杉矶线路1", titleWidth, rows) { measure(it, style.titleSp * font * density) }
                            val two = RouteCardTitle.fit("高速美国洛杉矶线路2", titleWidth, rows) { measure(it, style.titleSp * font * density) }
                            assertTrue("window=$window font=$font columns=$columns: $one", one.endsWith("1"))
                            assertTrue(two.endsWith("2"))
                            assertNotEquals(one, two)
                            assertTrue(one.split('\n').all { measure(it, style.titleSp * font * density) <= titleWidth })
                            assertTrue(rows in 1..2)
                            val gap = style.gapDp * density
                            val stacked = RouteCardLayout.stackCompactFooter(inner, protocol, compact, gap)
                            val actualInner = measured - 2 * (4f + style.horizontalDp) * density
                            val slot = RouteCardLayout.compactBadgeSlot(actualInner,
                                if (stacked) actualInner else preferred, protocol, gap, stacked)
                            assertTrue(slot <= actualInner)
                            assertTrue("measurement slot must fit compact receipt: $window/$font/$columns",
                                slot + .01f >= compact)
                            if (!stacked) assertTrue(actualInner - slot - gap >= protocol - .01f)
                            stacked
                        }
                        assertEquals("neighbor span rounding cannot change footer mode", 1, decisions.distinct().size)
                    }
                }
            }
        }
    }

    @Test fun staleParentWidthCannotForceWrongGeometryAndAuthoredLabelsStayIntact() {
        assertEquals(108, RouteCardLayout.uniformCardWidth(108, 900, 3))
        assertEquals(108, RouteCardLayout.uniformCardWidth(108, 0, 3))
        assertEquals(107, RouteCardLayout.uniformCardWidth(108, 324, 3))
        assertEquals(2, RouteCardLayout.titleRows(1.5f, supportsMultiline = true))
        assertEquals(1, RouteCardLayout.titleRows(1.5f, supportsMultiline = false))
        assertEquals("HY2", RouteCardPresentation.protocolSubtitle("Hysteria2", ""))
        assertEquals("Shadowsocks", RouteCardPresentation.protocolSubtitle("Shadowsocks", ""))
        assertEquals("Custom subscription title", RouteCardPresentation.protocolSubtitle("Hysteria2", "Custom subscription title"))
        assertEquals("线路12", RouteCardTitle.fit("线路12  ", 100f, 1) { measure(it, 12f) })
    }

    @Test fun productionToolbarAndRegionEntryKeepRealHitAreas() {
        val root = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
        val xml = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder()
            .parse(root.resolve("design/src/main/res/layout/design_proxy.xml"))
        val android = "http://schemas.android.com/apk/res/android"
        val nodes = xml.getElementsByTagName("*")
        fun byId(id: String) = (0 until nodes.length).map { nodes.item(it) as Element }
            .single { it.getAttributeNS(android, "id") == "@+id/$id" }
        for (id in listOf("search_view", "url_test_layout", "url_test_view", "menu_view",
            "region_filter_expand", "region_filter_clear")) {
            assertEquals(id, "48dp", byId(id).getAttributeNS(android, "layout_width"))
            assertEquals(id, "48dp", byId(id).getAttributeNS(android, "layout_height"))
        }
        val progress = byId("url_test_progress_view")
        assertEquals("24dp", progress.getAttributeNS(android, "layout_width"))
        assertEquals("@string/route_card_testing", progress.getAttributeNS(android, "contentDescription"))
        assertEquals("@drawable/bg_proxy_mode_track", byId("route_modes").getAttributeNS(android, "background"))
        for (id in listOf("route_mode_rule", "route_mode_global", "local_purpose_quick")) {
            assertEquals("48dp", byId(id).getAttributeNS(android, "minHeight"))
        }
        val routing = byId("local_purpose_quick")
        assertEquals(byId("region_filter_row"), routing.parentNode)
        assertEquals(routing, (0 until routing.parentNode.childNodes.length)
            .map { routing.parentNode.childNodes.item(it) }.filterIsInstance<Element>().last())
        val source = root.resolve("design/src/main/java/com/github/kr328/clash/design/ProxyDesign.kt").readText()
        assertTrue(source.contains("R.drawable.ic_local_purpose_entry"))
        assertTrue(source.contains("routeChipBackground(true, neutralFill = false, radiusDp = 12f)"))
        assertTrue(source.contains("val showRouting = effectiveMode == TunnelState.Mode.Rule"))
        val view = root.resolve("design/src/main/java/com/github/kr328/clash/design/component/ProxyView.kt").readText()
        assertTrue(view.contains("val radius = cfg.cardRadius"))
        assertTrue(view.contains("val titleTop = blockTop"))
        assertTrue(view.contains("stackBadge(uniformInner(this.width, cfg), cfg)"))
        assertFalse(view.contains("textScaleX"))
    }
}
