package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeSummaryGeometry
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import kotlin.math.roundToInt
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** UI wiring/geometry policy tests; no Android view inflation or service operation. */
class HomeTrafficHistoryCardIntegrationTest {
    private val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design")
    private val app = repo.resolve("app/src/main/java/com/github/kr328/clash")
    private val card = design.resolve("view/HomeTrafficRankingCard.kt").readText()
    private val main = app.resolve("MainActivity.kt").readText()
    private val designMain = design.resolve("MainDesign.kt").readText()

    @Test fun connectedHistoryPortDoesNotReplaceCurrentRankingWithoutDurableMarker() {
        assertTrue(main.contains("private val homeHistoryPort: HomeTrafficHistoryPort = remoteHomeTrafficHistoryPort()"))
        assertTrue(card.contains("val hasSnapshot = past.visible || snapshot != null"))
        assertTrue(card.contains("periodSelector.visibility = if (past.visible) VISIBLE else GONE"))
        assertTrue(card.contains("historyAction.visibility = if (past.visible) VISIBLE else GONE"))
        assertTrue(card.contains("val valid = if (past.visible) past.data?.rows?.get(dimension)"))
        assertTrue(card.contains("else data?.let { ranked(it, group) }"))
        assertTrue(card.contains("if (past.visible) past.canOpenActiveConnections else live"))
        assertTrue(card.contains("liveReadProfile = snapshot?.profileId?.takeIf { it == verifiedProfile }"))
        assertTrue(card.contains("else presentation.canOpenConnections(profileId, isShown)"))
        assertTrue(card.contains("TrafficHistoryPeriod.TODAY -> R.string.home_history_today"))
        assertTrue(card.contains("TrafficHistoryPeriod.THIS_MONTH -> R.string.home_history_this_month"))
        assertTrue(card.contains("TrafficHistoryPeriod.LAST_MONTH -> R.string.home_history_last_month"))
        assertTrue(card.contains("past.data != null && valid.isEmpty()"))
        assertTrue(card.contains("row.bindIdentity(group, HomeTrafficRankingDisplay.safeName(value.name), value.other, past.visible)"))
        assertTrue(card.contains("other -> context.getString(R.string.home_history_other)"))
        assertTrue(card.contains("""historical && category == Group.Websites && value.startsWith("service:")"""))
        assertTrue(card.contains("""LocalPurposeKind.fromWire(value.removePrefix("service:"))"""))
        assertTrue(card.contains("LocalPurposeRouteSheet.purposeLabelRes(it)"))
    }

    @Test fun clearConfirmationOnlyOnePortMutationWithIndependentReadbackAndNoRetryLoop() {
        val dialog = card.substringAfter("private fun showHistoryClearConfirmation()")
            .substringBefore("fun confirmProfile(")
        assertTrue(dialog.contains("history.requestClearConfirmation"))
        assertTrue(dialog.contains("R.string.home_history_clear_message"))
        assertTrue(dialog.contains("setNegativeButton(R.string.cancel, null)"))
        assertTrue(dialog.contains("history.confirmClear(prompt"))
        assertTrue(dialog.contains("history.cancelClearConfirmation(prompt)"))
        assertTrue(designMain.contains("requests.trySend(Request.ClearTrafficHistory)"))
        val operation = main.substringAfter("private fun MainDesign.clearHomeTrafficHistory")
            .substringBefore("private var trafficRankingJob")
        assertEquals(1, Regex("port\\.clear\\(").findAll(operation).count())
        assertTrue(operation.contains("withTimeoutOrNull(2500L)"))
        assertTrue(operation.contains("command.scope != homeHistoryScope"))
        assertTrue(operation.contains("command.expectedEpoch, command.expectedRevision"))
        assertTrue(operation.contains("TrafficHistoryClearResult.Unavailable"))
        assertTrue(operation.contains("job.invokeOnCompletion"))
        assertTrue(operation.contains("scheduleTrafficHistoryRead(force = true)"))
        assertFalse(operation.contains("withClash {"))
        val selector = card.substringAfter("periodTabs = HomeTrafficHistoryPresentation.periodOrder")
            .substringBefore("val selector = LinearLayout(context).apply")
        assertTrue(selector.contains("history.selectPeriod(period)"))
        assertFalse(selector.contains("refreshHistory"))
        assertFalse(selector.contains("submitHistoryClear"))
    }

    @Test fun localHistoryReadIsSingleFlightAndRetiresOnScopeOrLifecycleLoss() {
        val read = main.substringAfter("private fun MainDesign.scheduleTrafficHistoryRead")
            .substringBefore("private fun MainDesign.clearHomeTrafficHistory")
        assertEquals(1, Regex("port\\.readAll\\(").findAll(read).count())
        assertTrue(read.contains("homeHistoryReadJob?.isCompleted == false"))
        assertTrue(read.contains("homeHistoryClearJob?.isCompleted == false"))
        assertTrue(read.contains("val ticket = beginTrafficHistoryRead()"))
        assertTrue(read.contains("nextHomeHistoryRead = now + 30_000L"))
        assertTrue(read.contains("epoch == homeHistoryEpoch && homeHistoryScope == scope"))
        assertFalse(read.contains("withClash {"))
        val retire = main.substringAfter("private fun retireTrafficHistoryScope()")
            .substringBefore("private fun MainDesign.confirmHomeHistoryScope")
        assertTrue(retire.contains("homeHistoryEpoch++"))
        assertTrue(retire.contains("homeHistoryReadJob?.cancel()"))
        assertTrue(retire.contains("homeHistoryClearJob?.cancel()"))
        assertTrue(retire.contains("design?.invalidateTrafficHistoryScope()"))
        assertTrue(main.substringAfter("override fun onStop()").contains("retireTrafficHistoryScope()"))
        assertTrue(main.contains("confirmHomeHistoryScope(active)"))
        assertTrue(main.contains("profile?.takeIf { it.imported }"))
        assertTrue(main.substringAfter("override fun onProfileChanged()").substringBefore("override fun onProfileLoaded()")
            .contains("retireTrafficHistoryScope()"))
        assertTrue(main.substringAfter("override fun onProfileLoaded()").substringBefore("override fun onServiceRecreated()")
            .contains("retireTrafficHistoryScope()"))
        val ranking = main.substringAfter("private fun MainDesign.scheduleTrafficRanking()")
            .substringBefore("override suspend fun main()")
        assertTrue(ranking.contains("scheduleTrafficHistoryRead()"))
        assertEquals(1, Regex("homeHistoryPort\\.sampleActiveRanking\\(").findAll(ranking).count())
        assertTrue(ranking.contains("scope == null"))
        assertTrue(main.substringAfter("private fun stopTrafficRanking()")
            .substringBefore("private fun MainDesign.trafficRankingVisibleNow").contains("homeHistoryPort.retireRanking()"))
        assertTrue(retire.contains("homeHistoryPort.retireRanking()"))
        val remote = app.resolve("RemoteHomeTrafficHistoryPort.kt").readText()
        assertTrue(remote.contains("TrafficHistoryWire.decodeRead(manager.queryTrafficHistory"))
        assertTrue(remote.contains("expected.engine.name"))
        assertTrue(remote.contains("expectedEverRecorded = true"))
        assertTrue(remote.contains("manager.queryActiveTrafficRankingWithHistory"))
        assertFalse(remote.contains("withClash"))
        assertTrue(remote.contains("resource.isCurrent(remote)"))
    }

    @Test fun collapsingTheCardClosesConnectionsAndHidesBothTheHeaderActionsAndBody() {
        val click = card.substringAfter("heading.setOnClickListener {").substringBefore("\n        }")
        assertTrue(click.contains("collapsed = !collapsed"))
        assertTrue(click.contains("if (collapsed) leaveConnections()"))
        assertTrue(click.contains("updateDisclosure()"))
        assertFalse(click.contains("history.selectPeriod"))
        assertTrue(card.contains("private var collapsed = false"))
        assertTrue(card.contains("body.visibility = if (collapsed) GONE else VISIBLE"))
        assertTrue(card.contains("ViewCompat.setStateDescription(heading"))
        assertTrue(card.contains("body.addView(HorizontalScrollView"))
        assertTrue(card.contains("body.addView(connections.pager"))
        assertTrue(card.contains("body.addView(more,"))
        assertTrue(card.contains("!collapsed && group == Group.Connections"))
        val folded = card.substringAfter("private fun render()").substringAfter("if (collapsed) {")
            .substringBefore("val canOpen =")
        for (view in listOf("periodSelector", "scope", "historyAction"))
            assertTrue(folded.contains("$view.visibility = GONE"))
        assertTrue(folded.contains("return"))
    }

    @Test fun headingAndPeriodControlsRemainAccessibleAtTargetWidths() {
        val button = card.substringAfter("private val historyAction = ImageButton(context).apply")
            .substringBefore("private val periodSelector")
        assertTrue(button.contains("R.drawable.ic_home_broom"))
        assertTrue(button.contains("contentDescription = context.getString(R.string.home_history_clear)"))
        assertTrue(button.contains("isFocusable = true"))
        assertTrue(button.contains("isClickable = true"))
        assertTrue(button.contains("minimumWidth = dp(48)"))
        assertTrue(button.contains("minimumHeight = dp(48)"))
        assertTrue(card.contains("private val headerTarget = dp(48)"))
        assertTrue(card.contains("private val headerIcon = dp(18)"))
        assertTrue(card.contains("private val headerInset = (headerTarget - headerIcon) / 2"))
        assertTrue(card.contains("headerButtonParams() = LayoutParams(headerTarget, headerTarget)"))
        assertTrue(button.contains("setPadding(headerInset, headerInset, headerInset, headerInset)"))
        assertTrue(card.contains("R.drawable.ic_home_sync_outline"))
        val periods = card.substringAfter("periodTabs = HomeTrafficHistoryPresentation.periodOrder")
            .substringBefore("addView(HomeAdaptiveSummaryRow(context).apply")
        assertTrue(periods.contains("""TrafficHistoryPeriod.TODAY -> "D""""))
        assertTrue(periods.contains("""TrafficHistoryPeriod.THIS_MONTH -> "M""""))
        assertTrue(periods.contains("""TrafficHistoryPeriod.LAST_MONTH -> "L""""))
        assertTrue(periods.contains("contentDescription = context.getString("))
        assertTrue(periods.contains("R.string.home_history_today"))
        assertTrue(periods.contains("R.string.home_history_this_month"))
        assertTrue(periods.contains("R.string.home_history_last_month"))
        assertTrue(periods.contains("minimumWidth = dp(48)"))
        assertTrue(periods.contains("minimumHeight = dp(48)"))
        assertTrue(periods.contains("periodSelector.addView(this, headerButtonParams())"))
        val header = card.substringAfter("addView(HomeAdaptiveSummaryRow(context).apply")
            .substringBefore("val selector = LinearLayout(context).apply")
        assertTrue(header.indexOf("addView(periodSelector") in 0 until header.indexOf("addView(historyAction"))
        assertTrue(header.contains("addView(historyAction, headerButtonParams())"))
        val periodStyle = card.substringAfter("private fun stylePeriodTab(").substringBefore("private fun styleCategoryTab(")
        assertTrue(periodStyle.contains("maxOf(headerIcon, kotlin.math.ceil(tab.paint.fontSpacing)"))
        assertTrue(periodStyle.contains("InsetDrawable(chip, inset)"))
        assertTrue(periodStyle.contains("tab.setPadding(0, 0, 0, 0)"))
        assertFalse(card.contains("home_history_sampled_scope"))
        assertTrue(card.contains("context.resolveThemedColor"))
        for (screen in listOf(320, 360, 393, 412)) for (scale in listOf(1f, 1.3f, 1.5f)) {
            val available = screen - 32 - 32
            val estimatedPeriods = 48 * 3
            val estimatedClear = 48
            val trailing = estimatedPeriods + estimatedClear
            assertTrue(trailing <= available)
            // Allow for the localised title, 20 dp arrow, 4 dp gap and rounding.
            val primary = (92 * scale + 26).roundToInt()
            val arrange = HomeSummaryGeometry.arrange(available, trailing, primary, 8)
            if (arrange.stacked) assertEquals(available, arrange.primaryWidth)
            else assertTrue(arrange.primaryWidth >= primary)
            assertTrue(available >= 4 * 48)
        }
        val names = listOf("values", "values-zh", "values-zh-rHK", "values-zh-rTW").map { locale ->
            val file = repo.resolve("design/src/main/res/$locale/home_traffic_history.xml")
            val xml = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file).getElementsByTagName("string")
            (0 until xml.length).map { (xml.item(it) as Element).getAttribute("name") }.toSet()
        }
        assertEquals(14, names.first().size)
        assertTrue(names.all { it == names.first() })
    }
}
