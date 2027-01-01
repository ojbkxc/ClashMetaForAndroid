package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeConnectionSlice
import java.io.File
import org.junit.Assert.*
import org.junit.Test

/** Wiring checks for the shared Android surface. Not a device/view-inflation test. */
class HomeActiveConnectionsEntryTest {
    private val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val app = repo.resolve("app/src/main/java/com/github/kr328/clash")
    private val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
    private val card = design.resolve("view/HomeTrafficRankingCard.kt").readText()
    private val main = app.resolve("MainActivity.kt").readText()

    @Test fun thirdTabSharesRankingControlsAndNeverLaunchesAnotherScreen() {
        assertFalse(main.contains("ConnectionsActivity"))
        assertFalse(repo.resolve("app/src/main/AndroidManifest.xml").readText().contains(".ConnectionsActivity"))
        assertFalse(design.resolve("MainDesign.kt").readText().contains("Request.OpenConnections"))
        assertTrue(card.contains("enum class Group { Apps, Websites, Connections }"))
        assertTrue(card.contains("tabs = listOf(R.string.home_rank_apps, R.string.home_rank_websites, R.string.home_rank_connections)"))
        val tabs = card.substringAfter("tabs = listOf(").substringBefore("addView(HorizontalScrollView")
        for (token in listOf("minimumWidth = dp(48)", "minimumHeight = dp(48)", "isFocusable = true",
            "isClickable = true", "selector.addView(this", "if (!hasVisibleRanking(verifiedProfile))",
            "if (group == Group.Connections) refreshConnections()")) assertTrue(token, tabs.contains(token))
        assertTrue(card.contains("styleCategoryTab(tab, group.ordinal == i, hasSnapshot)"))
        assertTrue(card.contains("addView(connectionList, spaced(2))"))
        assertTrue(card.contains("group = lastRanking"))
        val inline = card.substringAfter("if (showingConnections) {").substringBefore("val data = snapshot")
        assertTrue(inline.contains("periodSelector.visibility = GONE"))
        assertTrue(inline.contains("more.visibility = GONE"))
        assertTrue(inline.contains("return"))
        assertTrue(card.contains("Group.Apps -> TrafficHistoryDimension.APPLICATION"))
        assertTrue(card.contains("Group.Websites -> TrafficHistoryDimension.WEBSITE"))
        assertTrue(card.contains("setOnClickListener { expanded = !expanded; render() }"))
    }

    @Test fun userDrivenPageIsBoundToVerifiedForegroundAndRetiredOnExit() {
        val controller = app.resolve("HomeConnectionsController.kt").readText()
        assertTrue(main.contains("design.trafficRankingVisibleNow() &&"))
        assertTrue(main.contains("design.canOpenActiveConnections(it)"))
        assertTrue(controller.contains("profile != expected || !resource.isCurrent(remote)"))
        assertTrue(controller.contains("if (ticket != epoch) return@launch"))
        assertTrue(controller.contains("if (visibleProfile() != expected)"))
        assertTrue(controller.contains("window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)"))
        assertTrue(controller.contains("if (ownsSecureFlag) window.clearFlags("))
        assertTrue(controller.contains("closeActiveConnectionView(old.id)"))
        assertFalse(controller.contains("while ("))
        assertTrue(card.contains("connections.onRequest(ConnectionsDesign.Request.Close)"))
        for (method in listOf("fun pause()", "fun invalidateProfileConfirmation()", "fun invalidateHistoryScope()",
            "fun onDetachedFromWindow()")) {
            assertTrue(method, card.substringAfter(method).substringBefore("\n    }").contains("leaveConnections()"))
        }
    }

    @Test fun everyBoundedPageIsReachableInBothDirectionsWithoutRepeatingOrSkippingRows() {
        for (size in 0..32) {
            val slice = HomeConnectionSlice(size, false)
            val seen = mutableListOf<Int>()
            assertFalse(slice.move(false))
            do {
                assertTrue(slice.end - slice.start in 0..5)
                seen += slice.start until slice.end
            } while (slice.move(true))
            assertEquals((0 until size).toList(), seen)
            val back = HomeConnectionSlice(size, true)
            assertEquals(slice.start, back.start)
            do {
                assertEquals(slice.start, back.start)
                assertEquals(slice.end, back.end)
                assertEquals(slice.move(false), back.move(false))
            } while (back.hasPrevious)
            assertEquals(0, back.start)
        }
    }
}
