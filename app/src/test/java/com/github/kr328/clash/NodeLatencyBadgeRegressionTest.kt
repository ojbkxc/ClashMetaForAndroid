package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteCardPresentation
import com.github.kr328.clash.design.model.RouteCardPresentation.Badge
import com.github.kr328.clash.design.model.RouteCardPresentation.BadgeKind
import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.RouteLatencyLabel
import java.io.File
import java.util.Locale
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element

class NodeLatencyBadgeRegressionTest {
    @Test fun expiredDirectSampleYieldsOnlyToFreshWebsiteEvidence() {
        fun receipt(directTtl: Long, siteTtl: Long, failed: Boolean = false) =
            RouteCardPresentation.badge(RouteDisplayLatency.from(
                RouteLatencyLabel.Numeric, 239, directTtl, if (failed) 65535 else 1311,
                siteTtl, failed))

        assertEquals(Badge(BadgeKind.DirectMs, 239), receipt(50, 50))
        assertEquals(Badge(BadgeKind.ProxyMs, 1311), receipt(0, 50))
        assertEquals(Badge(BadgeKind.Unknown), receipt(0, 0))
        assertEquals(Badge(BadgeKind.WebsiteFailed), receipt(0, 50, failed = true))
        assertEquals(Badge(BadgeKind.DirectMsWithWebsiteFailure, 239), receipt(50, 50, failed = true))
    }

    @Test fun noLanguageOrAppOverlayCanReintroduceWordsBeforeSuccessfulNumbers() {
        val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
        val expected = mapOf("route_card_direct_ms" to "1311ms", "route_card_proxy_ms" to "↗1311ms")
        val defaults = mutableSetOf<String>()
        val parser = DocumentBuilderFactory.newInstance().newDocumentBuilder()
        // Check every values qualifier, not just Chinese, and include overlays outside the original XML file.
        for (module in listOf("design", "app")) {
            for (f in repo.resolve("$module/src").walkTopDown().filter {
                it.isFile && it.extension == "xml" && it.parentFile.name.startsWith("values") &&
                    it.parentFile.parentFile.name == "res"
            }) {
                val xml = f.readText()
                if (expected.keys.none { it in xml }) continue
                val strings = parser.parse(f).getElementsByTagName("string")
                for (index in 0 until strings.length) {
                    val entry = strings.item(index) as Element
                    val name = entry.getAttribute("name")
                    val visible = expected[name] ?: continue
                    assertEquals(f.relativeTo(repo).path, visible,
                        String.format(Locale.ROOT, entry.textContent, 1311))
                    if (f.parentFile.name == "values") defaults.add(name)
                }
            }
        }
        assertTrue("missing default numeric badge resource", defaults.containsAll(expected.keys))
    }
}
