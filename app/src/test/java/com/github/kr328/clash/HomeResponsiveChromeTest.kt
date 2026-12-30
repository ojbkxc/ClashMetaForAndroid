package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

class HomeResponsiveChromeTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val android = "http://schemas.android.com/apk/res/android"
    private val nodes = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        .newDocumentBuilder().parse(repo.resolve("design/src/main/res/layout/design_main.xml")).getElementsByTagName("*")
    private fun view(id: String): Element = (0 until nodes.length).map { nodes.item(it) as Element }
        .single { it.getAttributeNS(android, "id") == "@+id/$id" }
    private fun attr(id: String, name: String) = view(id).getAttributeNS(android, name)

    @Test fun titleCannotTruncateFreshLatencyOrLoseRouteSuffix() {
        val node = view("home_node_title")
        val plan = view("home_node_plan")
        val delay = view("home_node_delay")
        assertEquals(node.parentNode, plan.parentNode)
        assertEquals(node.parentNode.parentNode, delay.parentNode)
        assertEquals(view("home_node_summary"), delay.parentNode)
        assertTrue(view("home_node_summary").tagName.endsWith("HomeAdaptiveSummaryRow"))
        assertEquals("middle", attr("home_node_title", "ellipsize"))
        assertEquals("wrap_content", attr("home_node_delay", "layout_width"))
        assertEquals("gone", attr("home_node_delay", "visibility"))
        assertEquals("12sp", attr("home_node_plan", "textSize"))
        assertEquals("true", attr("card_proxy", "clickable"))
    }

    @Test fun subscriptionManagementAndActionsAreIndependentAdaptiveSiblings() {
        val summary = view("home_profile_summary")
        val manage = view("home_profile_open_row")
        val actions = view("home_profile_actions")
        assertTrue(summary.tagName.endsWith("HomeAdaptiveSummaryRow"))
        assertEquals(summary, manage.parentNode)
        assertEquals(summary, actions.parentNode)
        assertEquals(actions, view("btn_import_subscription").parentNode)
        assertEquals(actions, view("btn_quick_sync").parentNode)
        assertEquals("48dp", attr("home_profile_open_row", "minHeight"))
        assertEquals("true", attr("home_profile_open_row", "clickable"))
        val app = "http://schemas.android.com/apk/res-auto"
        assertEquals("4dp", view("profile_flow_progress_bar").getAttributeNS(app, "trackThickness"))
        assertEquals("no", attr("profile_flow_progress_bar", "importantForAccessibility"))
    }

    @Test fun trafficRankingIsGoneWithoutReservedSpaceAndCanSampleWhileHidden() {
        val ranking = view("home_traffic_ranking")
        assertEquals(view("home_readable_body"), ranking.parentNode)
        assertEquals("wrap_content", attr("home_traffic_ranking", "layout_height"))
        assertEquals("gone", attr("home_traffic_ranking", "visibility"))
        // It is a direct LinearLayout child: GONE removes its height and margin
        // in the shared light/dark layout. No wrapper or placeholder is reserved.
        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt").readText()
        val poll = design.substringAfter("fun trafficRankingVisible(): Boolean =")
            .substringBefore("fun showTrafficRanking")
        assertTrue(poll.contains("root.hasWindowFocus()"))
        assertTrue(poll.contains("root.getGlobalVisibleRect"))
        assertFalse(poll.contains("homeTrafficRanking"))
        val card = repo.resolve("design/src/main/java/com/github/kr328/clash/design/view/HomeTrafficRankingCard.kt").readText()
        assertTrue(card.contains("presentation.observe(snapshot)"))
        assertTrue(card.contains("val observed = presentation.snapshot"))
        assertTrue(card.contains("visibility = if (data == null) GONE else VISIBLE"))
    }

    @Test fun paddedTouchTargetsAndTabularValues() {
        assertEquals("132dp", attr("status_icon", "layout_width"))
        assertEquals("132dp", attr("status_icon", "layout_height"))
        assertEquals("com.github.kr328.clash.design.view.HomeGlobeButton", view("status_icon").tagName)
        assertTrue(attr("status_icon", "onClick").contains("onPowerClicked"))
        assertEquals("48dp", attr("status_title", "minHeight"))
        for (id in listOf("btn_import_subscription", "btn_quick_sync", "settings_button"))
            assertEquals("48dp", attr(id, "layout_height"))
        for (id in listOf("traffic_upload", "traffic_download", "home_node_delay", "profile_flow_info", "profile_flow_percent"))
            assertEquals("tnum", attr(id, "fontFeatureSettings"))
        for (id in listOf("home_header", "home_readable_body")) {
            assertEquals("16dp", attr(id, "paddingStart"))
            assertEquals("16dp", attr(id, "paddingEnd"))
        }
    }
}
