package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** Wiring checks for the shared Android surface. Not a device/view-inflation test. */
class HomeActiveConnectionsEntryTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val app = repo.resolve("app/src/main/java/com/github/kr328/clash")
    private val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
    private val card = design.resolve("view/HomeTrafficRankingCard.kt").readText()
    private val main = app.resolve("MainActivity.kt").readText()

    @Test fun onlyHomeCanLaunchExistingNonExportedReadOnlyPageOnExplicitClick() {
        assertEquals(listOf("MainActivity.kt"), app.walkTopDown().filter { it.extension == "kt" }
            .filter { it.readText().contains("startActivity(ConnectionsActivity::class.intent)") }
            .map { it.name }.toList())
        assertTrue(design.resolve("MainDesign.kt").readText().contains(
            "binding.homeTrafficRanking.setOnOpenConnectionsListener { request(Request.OpenConnections) }"))
        val action = main.substringAfter("MainDesign.Request.OpenConnections -> {")
            .substringBefore("MainDesign.Request.RefreshTrafficHistory ->")
        assertTrue(action.contains("!connectionsLaunchPending && !isFinishing && !isDestroyed"))
        assertTrue(action.contains("design.trafficRankingVisibleNow()"))
        assertTrue(action.contains("design.canOpenActiveConnections(homeReadback.activeProfileId)"))
        assertTrue(action.contains("connectionsLaunchPending = true"))
        assertFalse(action.contains("Clash.isRust"))
        assertTrue(main.substringAfter("Event.ActivityStart -> {").substringBefore("design.markHomeRouteUnconfirmed()")
            .contains("connectionsLaunchPending = false"))
        val ns = "http://schemas.android.com/apk/res/android"
        val nodes = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(repo.resolve("app/src/main/AndroidManifest.xml")).getElementsByTagName("activity")
        val page = (0 until nodes.length).map { nodes.item(it) as Element }
            .single { it.getAttributeNS(ns, "name") == ".ConnectionsActivity" }
        assertEquals("false", page.getAttributeNS(ns, "exported"))
        val existing = app.resolve("ConnectionsActivity.kt").readText()
        assertTrue(existing.contains("FLAG_SECURE"))
        assertTrue(existing.contains("Event.ActivityStart -> request(page, ConnectionsDesign.Request.Refresh)"))
        assertTrue(existing.contains("Event.ClashStop, Event.ActivityStop -> retire"))
    }

    @Test fun rankingHeaderUsesRealAccessibleButtonAndKeepsExistingScopeTabsAndExpansion() {
        val label = card.substringAfter("private val connectionsLabel = text(13f, muted, medium = true).apply {")
            .substringBefore("private val connectionsChevron")
        val tab = card.substringAfter("private val connectionsTab = LinearLayout(context).apply {")
            .substringBefore("private val scope")
        assertTrue(label.contains("setText(R.string.home_rank_connections)"))
        assertTrue(tab.contains("minimumWidth = dp(48)"))
        assertTrue(tab.contains("minimumHeight = dp(48)"))
        assertTrue(tab.contains("isFocusable = true"))
        assertTrue(tab.contains("isClickable = true"))
        assertTrue(tab.contains("contentDescription = context.getString(R.string.connection_tools_connections)"))
        assertTrue(tab.contains("visibility = GONE"))
        assertTrue(card.contains("selector.addView(connectionsTab, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, 1f))"))
        assertTrue(card.contains("addView(HorizontalScrollView(context).apply"))
        assertTrue(card.contains("isFillViewport = true"))
        assertFalse(card.contains("openConnections"))
        assertTrue(card.contains("enum class Group { Apps, Websites, Nodes }"))
        assertTrue(card.contains("tabs = listOf(R.string.home_rank_apps, R.string.home_rank_websites, R.string.home_rank_nodes)"))
        assertTrue(card.contains("Group.Apps -> data.applications"))
        assertTrue(card.contains("Group.Websites -> data.websites"))
        assertTrue(card.contains("Group.Nodes -> data.nodes"))
        assertTrue(card.contains("Group.Apps -> TrafficHistoryDimension.APPLICATION"))
        assertTrue(card.contains("Group.Websites -> TrafficHistoryDimension.WEBSITE"))
        assertTrue(card.contains("Group.Nodes -> TrafficHistoryDimension.NODE"))
        assertTrue(card.contains("Group.Nodes -> R.drawable.ic_home_node_outline to R.string.home_rank_unknown_node"))
        assertTrue(card.contains("""category == Group.Nodes && value == "DIRECT""""))
        val tabs = card.substringAfter("tabs = listOf(").substringBefore("selector.addView(connectionsTab")
        assertTrue(tabs.contains("minimumWidth = dp(48)"))
        assertTrue(tabs.contains("minimumHeight = dp(48)"))
        assertTrue(tabs.contains("selector.addView(this, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, 1f))"))
        assertTrue(card.contains("data?.sampled == true && !(group == Group.Nodes && data.sessionNodes) -> R.string.home_rank_scope"))
        assertTrue(card.contains("addView(HomeAdaptiveSummaryRow(context).apply"))
        assertTrue(card.contains("addView(title)"))
        assertTrue(card.contains("addView(scope)"))
        assertTrue(card.contains("connectionsTab.visibility = if (hasSnapshot) VISIBLE else GONE"))
        assertTrue(card.contains("else presentation.canOpenConnections(profileId, isShown)"))
        assertTrue(card.contains("presentation.observe(snapshot)"))
        assertTrue(card.contains("connectionsTab.isEnabled = canOpen"))
        assertTrue(card.contains("!live -> R.string.home_rank_previous_sample"))
        assertTrue(card.contains("visibility = if (hasSnapshot) VISIBLE else GONE"))
        assertTrue(card.contains("setOnClickListener { expanded = !expanded; render() }"))
        assertTrue(card.contains("if (hasVisibleRanking(verifiedProfile)) onClick()"))
    }
}
