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
            .substringBefore("addView(periodSelector")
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

    @Test fun headingAndPeriodControlsRemainAccessibleAtTargetWidths() {
        val button = card.substringAfter("private val historyAction = Button(context).apply")
            .substringBefore("private val periodSelector")
        assertTrue(button.contains("minWidth = dp(48)"))
        assertTrue(button.contains("minHeight = dp(48)"))
        assertTrue(button.contains("maxWidth = dp(100)"))
        val periods = card.substringAfter("periodTabs = HomeTrafficHistoryPresentation.periodOrder")
            .substringBefore("addView(periodSelector")
        assertTrue(periods.contains("minHeight = dp(48)"))
        assertTrue(periods.contains("minWidth = dp(48)"))
        assertTrue(periods.contains("LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f)"))
        assertFalse(periods.contains("maxLines"))
        assertTrue(card.contains("addView(HomeAdaptiveSummaryRow(context).apply"))
        assertTrue(card.contains("val connectionMaxWidth = if (past.visible) dp(160)"))
        assertTrue(card.contains("context.resolveThemedColor"))
        for (screen in listOf(320, 360, 393, 412)) for (scale in listOf(1f, 1.3f, 1.5f)) {
            val available = screen - 32 - 24
            val estimatedActive = (90 * scale).roundToInt().coerceIn(48, 160)
            val estimatedClear = (50 * scale).roundToInt().coerceIn(48, 100)
            val trailing = estimatedActive + 4 + estimatedClear
            assertTrue(trailing <= available)
            val primary = (104 * scale).roundToInt()
            val arrange = HomeSummaryGeometry.arrange(available, trailing, primary, 8)
            if (arrange.stacked) assertEquals(available, arrange.primaryWidth)
            else assertTrue(arrange.primaryWidth >= primary)
            assertTrue((available - 8) / 3 >= 48)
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
