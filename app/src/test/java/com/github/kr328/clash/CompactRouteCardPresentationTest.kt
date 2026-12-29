package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteCardLayout
import com.github.kr328.clash.design.model.RouteCardPresentation
import com.github.kr328.clash.design.model.RouteCardPresentation.BadgeKind
import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.RouteLatencyLabel
import org.junit.Assert.*
import org.junit.Test
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.w3c.dom.Element

class CompactRouteCardPresentationTest {
    @Test fun stockNamesAreCompactWithoutChangingAuthoredLabels() {
        assertEquals("HY2", RouteCardPresentation.protocolSubtitle("Hysteria2", "Hysteria2"))
        assertEquals("AnyTLS", RouteCardPresentation.protocolSubtitle("AnyTLS", "anytls"))
        assertEquals("VLESS", RouteCardPresentation.protocolSubtitle("Vless", "Vless"))
        assertEquals("Premium Japan", RouteCardPresentation.protocolSubtitle("Hysteria2", "Premium Japan"))
        assertEquals("SS", RouteCardPresentation.protocolSubtitle("Shadowsocks", "SS"))
    }

    @Test fun missingAndFailedTestsRemainTruthfulAndMixedReceiptsKeepTheirRtt() {
        fun badge(type: RouteLatencyLabel, direct: Int = 65535, site: Int = 65535,
                  siteTtl: Long = 0, failed: Boolean = false, directTtl: Long = 1000) =
            RouteCardPresentation.badge(RouteDisplayLatency.from(type, direct, directTtl, site, siteTtl, failed))

        for (status in listOf(
            RouteLatencyLabel.Unknown, RouteLatencyLabel.Pending, RouteLatencyLabel.Unsupported,
            RouteLatencyLabel.Unavailable, RouteLatencyLabel.Failed)) {
            assertEquals(BadgeKind.Hidden, badge(status).kind)
            assertEquals(BadgeKind.ProxyMs, badge(status, site = 800, siteTtl = 1000).kind)
        }
        assertEquals(BadgeKind.Hidden, badge(RouteLatencyLabel.Hidden, site = 800, siteTtl = 1000).kind)
        assertEquals(BadgeKind.Hidden, badge(RouteLatencyLabel.Unknown, siteTtl = 1000, failed = true).kind)
        assertEquals(RouteCardPresentation.Badge(BadgeKind.DirectMs, 38),
            badge(RouteLatencyLabel.Numeric, direct = 38))
        assertEquals(RouteCardPresentation.Badge(BadgeKind.DirectMs, 38),
            badge(RouteLatencyLabel.Numeric, direct = 38, siteTtl = 1000, failed = true))
        assertEquals(BadgeKind.DirectMs, badge(RouteLatencyLabel.Numeric, direct = 38, failed = true).kind)
        assertEquals(BadgeKind.Hidden, badge(RouteLatencyLabel.Numeric, direct = 38,
            directTtl = 0, siteTtl = 1000, failed = true).kind)
        assertEquals(BadgeKind.Hidden, badge(RouteLatencyLabel.Numeric, direct = 38, directTtl = 0).kind)
    }

    @Test fun everyKnownNumericBoundaryRequiresActualFreshEvidence() {
        for (reading in listOf(1, 337, 65534)) {
            val both = RouteDisplayLatency.from(RouteLatencyLabel.Numeric, reading, 1, 123, 1)
            assertEquals(RouteCardPresentation.Badge(BadgeKind.DirectMs, reading),
                RouteCardPresentation.badge(both))
            val fallback = RouteDisplayLatency.from(RouteLatencyLabel.Numeric, reading, 0, reading, 1)
            assertEquals(RouteCardPresentation.Badge(BadgeKind.ProxyMs, reading),
                RouteCardPresentation.badge(fallback))
        }
        for (invalid in listOf(Int.MIN_VALUE, -1, 0, 65535, 65536, Int.MAX_VALUE)) {
            val bad = RouteDisplayLatency.from(RouteLatencyLabel.Numeric, invalid, 1000, invalid, 1000)
            assertEquals(RouteCardPresentation.Badge(BadgeKind.Hidden), RouteCardPresentation.badge(bad))
        }
        assertEquals(BadgeKind.Hidden, RouteCardPresentation.badge(RouteDisplayLatency(
            RouteLatencyLabel.Failed, 20, 65535, true)).kind)
        assertEquals(BadgeKind.Hidden, RouteCardPresentation.badge(RouteDisplayLatency(
            RouteLatencyLabel.Hidden, 50, 50)).kind)
        assertEquals(BadgeKind.Hidden, RouteCardPresentation.badge(RouteDisplayLatency(
            RouteLatencyLabel.Numeric, 65535, 20, true)).kind)
    }

    @Test fun commonWidthsReserveOneFooterRowAndProtocolBeforeBadge() {
        val protocol = 35f
        val typicalBadge = 54f
        val gap = 4f
        assertFalse(RouteCardLayout.stackCompactFooter(96f, protocol, typicalBadge, gap))
        assertTrue(RouteCardLayout.stackCompactFooter(70f, protocol, typicalBadge, gap))
        for (badge in listOf(0f, 10f, 50f, 61f, 130f)) {
            val slot = RouteCardLayout.compactBadgeSlot(96f, badge, protocol, gap, stacked = false)
            assertTrue(slot >= 0f && slot <= badge)
            assertTrue(96f - slot - gap >= protocol)
            assertEquals(badge.coerceAtMost(70f), RouteCardLayout.compactBadgeSlot(
                70f, badge, protocol, gap, stacked = true), .001f)
        }
    }

    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val sourceBase = repo.resolve("design/src/main/java/com/github/kr328/clash/design/component")
    private val res = repo.resolve("design/src/main/res")

    @Test fun productionComponentUsesWidthOnlyGeometryAndAccessibleConfirmedChoice() {
        val view = sourceBase.resolve("ProxyView.kt").readText()
        val state = sourceBase.resolve("ProxyViewState.kt").readText()
        assertTrue(view.contains("setMaxLines(cfg.titleRows)"))
        assertTrue(view.contains("val stacked = stackBadge(inner, cfg)"))
        assertTrue(view.contains("footerHeight(cfg, stacked)"))
        assertTrue(view.contains("measuredFooterStack else stackBadge"))
        assertFalse(view.contains("stackBadge(innerWidth, badgeWidth, state)"))
        assertTrue(view.contains("RouteCardLayout.compactBadgeSlot"))
        assertTrue(view.contains("row.subtitleDescription, details.direct, details.website"))
        assertTrue(view.contains("RouteCardTitle.fit(state.title"))
        assertTrue(view.contains("GridLayoutManager.LayoutParams"))
        assertFalse(view.contains("textScaleX"))
        assertTrue(view.contains("state.isSelected || state.automaticGroup"))
        assertTrue(state.contains("val choice = link?.now.orEmpty()"))
        assertTrue(state.contains("if (choice.isBlank()) groupLabel"))
        assertTrue(state.contains("proxy.name == parent.now"))
        assertTrue(state.contains("BadgeKind.Hidden -> \"\""))
        assertTrue(state.contains("BadgeKind.DirectMs ->"))
        assertTrue(state.contains("BadgeKind.ProxyMs ->"))
        assertFalse(state.contains("delayText = if (testing)"))
        assertFalse(state.contains("delayFailureColor"))
        assertFalse(view.contains("route_card_website_failed"))
        assertFalse(view.contains("route_card_direct_and_website_failed"))
        assertTrue(view.contains("if (!stack && state.latency != RouteLatencyLabel.Hidden)"))
    }

    @Test fun numericCardsAndDetailedHelpAgreeInAllExistingLocales() {
        val parser = DocumentBuilderFactory.newInstance().newDocumentBuilder()
        fun entries(path: String): Map<String, String> {
            val nodes = parser.parse(res.resolve(path)).getElementsByTagName("string")
            return (0 until nodes.length).associate {
                val node = nodes.item(it) as Element
                node.getAttribute("name") to node.textContent
            }
        }
        val default = entries("values/route_card_compact.xml")
        assertEquals("%1\$dms", default["route_card_direct_ms"])
        assertEquals("%1\$dms", default["route_card_proxy_ms"])
        assertFalse(default.containsKey("route_card_direct_and_website_failed"))
        assertFalse(default.containsKey("route_card_website_failed"))
        for (locale in listOf("values", "values-zh", "values-zh-rHK", "values-zh-rTW",
            "values-ja-rJP", "values-ko-rKR", "values-ru", "values-vi")) {
            val local = entries("$locale/route_card_compact.xml")
            if (locale != "values") assertFalse(local.containsKey("route_card_proxy_ms"))
            val help = local["route_latency_help_body"] ?: entries("$locale/route_list.xml")["route_latency_help_body"]
            assertFalse(help.isNullOrBlank())
            assertFalse(help.orEmpty().contains("↗"))
            assertFalse(help.orEmpty().contains("!"))
            assertFalse(local.containsKey("route_card_direct_and_website_failed"))
        }
    }

    @Test fun existingNodeActionsAndAccessibilityRetainMeasurementTypesAndFailures() {
        val detail = sourceBase.resolve("RouteLatencyDetails.kt").readText()
        val dialog = sourceBase.resolve("NodeActionsDialog.kt").readText()
        val view = sourceBase.resolve("ProxyView.kt").readText()
        val state = sourceBase.resolve("ProxyViewState.kt").readText()
        val design = sourceBase.parentFile.resolve("ProxyDesign.kt").readText()
        assertTrue(detail.contains("node_tcp_latency_ms"))
        assertTrue(detail.contains("node_quic_latency_ms"))
        assertTrue(detail.contains("route_proxy_latency_description"))
        assertTrue(detail.contains("route_proxy_failed_description"))
        assertTrue(detail.contains("proxy.routeFreshForMs > 0"))
        assertTrue(view.contains("describeRouteLatency(context, proxy, row.displayLatency)"))
        assertTrue(view.contains("if (row.testing)"))
        assertTrue(dialog.contains("latencyDetails.isNotBlank()"))
        assertTrue(design.contains("latencyDetails = describeRouteLatency(context, proxy).text()"))
        assertFalse(state.contains("route_card_testing"))
    }
}
