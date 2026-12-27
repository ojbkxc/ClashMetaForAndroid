package com.github.kr328.clash

import com.github.kr328.clash.design.model.*
import org.junit.Assert.*
import org.junit.Test

/**
 * Cross-contract regressions for the proxy page. These cover actual pure
 * presentation and stale-request gates used by the Android UI; they are not
 * instrumented device or upstream routing tests.
 */
class ProxyPageInteractionContractTest {
    @Test fun regionsReflectPresentNodeNamesAndNotFixedEmptyChoices() {
        val names = listOf("美国洛杉矶", "日本2", "台湾01", "香港1")
        val available = RouteRegionPreset.availablePatterns(names)
        assertEquals(setOf("", RouteRegionPreset.UnitedStates.pattern, RouteRegionPreset.Japan.pattern,
            RouteRegionPreset.Taiwan.pattern, RouteRegionPreset.HongKong.pattern), available)
        assertEquals(setOf(""), RouteRegionPreset.availablePatterns(emptyList()))
        assertEquals(setOf("", RouteRegionPreset.Japan.pattern, "🇨🇦"),
            RouteRegionPreset.availablePatterns(listOf("🇯🇵 日本", "🇨🇦 加拿大")))
    }

    @Test fun oneManualGroupDoesNotShowRedundantChooserAndAutomaticGroupsAreNotDefault() {
        val groups = listOf("自动选择", "故障转移", "蓝星", "AI")
        val single = setOf("蓝星")
        assertEquals(2, RouteScope.Rule.preferredRulePage(groups, single, "自动选择"))
        assertEquals(listOf(2), RouteScope.Rule.ruleNavigationChoices(groups, single, 2))
        assertEquals(listOf(0, 2), RouteScope.Rule.ruleNavigationChoices(groups, single, 0))
        assertEquals(listOf(2, 3), RouteScope.Rule.ruleNavigationChoices(groups, setOf("蓝星", "AI"), 2))
    }

    @Test fun successiveRegionFiltersAndClearRestoreOriginalCandidatesAndOrder() {
        val all = listOf("香港 01", "JP-02", "Singapore-01", "大阪 03",
            "Russia-04", "US-05", "Business 06", "韩国 07")
        val jp = RouteRegionFilter(RouteRegionPreset.Japan.pattern)
        val hk = RouteRegionFilter(RouteRegionPreset.HongKong.pattern)
        val us = RouteRegionFilter(RouteRegionPreset.UnitedStates.pattern)
        assertEquals(listOf("JP-02", "大阪 03"), all.filter(jp::matches))
        assertEquals(listOf("香港 01"), all.filter(hk::matches))
        assertEquals(listOf("US-05"), all.filter(us::matches))
        // A second filter starts from the authoritative snapshot, not the previous subset.
        assertEquals(RouteListHint.None, RouteListHint.from(all.size, all.count(us::matches), false, true))
        assertEquals(RouteListHint.Loading, RouteListHint.from(all.size, 0, false, false))
        assertEquals(all, all.filter(RouteRegionFilter(RouteRegionPreset.All.pattern)::matches))
    }

    @Test fun modeSwitchAndReorderedGroupsRejectPriorReadAndPendingWriteEvenIfIndexReused() {
        val old = listOf("AI", "Media", "GLOBAL")
        val reordered = listOf("GLOBAL", "Media", "AI")
        val reads = VisibleRouteLoad()
        val writes = RouteSelectionGate()
        val page = RouteScope.Rule.initialPage(old, "AI")
        val read = checkNotNull(reads.request(page, 11))
        val selection = checkNotNull(writes.request(page, "JP-02", 11, "US-05"))

        reads.invalidate()
        writes.invalidate()
        val global = RouteScope.Global.pageAfterTransition(RouteScope.Rule, reordered, page, "AI")
        assertEquals(page, global) // same integer index now names a different group
        val next = checkNotNull(reads.request(global, 12))
        assertFalse(reads.isCurrent(read))
        assertFalse(writes.isInScope(selection, 12))
        reads.complete(read)
        assertTrue(reads.isPending(global))
        assertTrue(reads.isCurrent(next))

        assertEquals(2, RouteScope.Rule.pageAfterTransition(RouteScope.Global, reordered, global, "AI"))
        assertFalse(RouteScope.Global.allows("AI"))
        assertEquals(-1, RouteScope.Direct.initialPage(reordered, "AI"))
    }

    @Test fun onlyRealManualPurposeGroupsAreCategorizedAndGlobalNeverUsesPurposeAsFallback() {
        val groups = listOf("🎬 流媒体", "AI", "Google AI", "GLOBAL", "Telegram", "Google")
        val manual = setOf("🎬 流媒体", "Google AI", "GLOBAL", "Google")
        assertEquals(listOf(RoutePurpose.Streaming, RoutePurpose.Other, RoutePurpose.Other,
            RoutePurpose.Other, RoutePurpose.Other, RoutePurpose.Google),
            groups.map { RoutePurpose.of(it, it in manual) })
        assertEquals(3, RouteScope.Global.initialPage(groups, "Google"))
        assertEquals(-1, RouteScope.Global.initialPage(groups.filterNot { it == "GLOBAL" }, "Google"))
    }

    @Test fun proxyFallbackNeverMasqueradesAsDirectAndExpiredOrHiddenActionsRemainBlank() {
        val failed = RouteLatencyLabel.from(false, 65535, "", "failed", "Vless")
        val fallback = RouteDisplayLatency.from(failed, 65535, 0, 42, 2000)
        assertEquals(RouteLatencyLabel.Failed, fallback.direct)
        assertNull(fallback.directMs)
        assertEquals(42, fallback.proxyMs)
        val expired = RouteDisplayLatency.from(failed, 65535, 0, 42, 0)
        assertTrue(expired.needsFallback)
        assertNull(expired.proxyMs)
        val measured = RouteLatencyLabel.from(false, 60, "tcp", "measured", "Vless")
        assertEquals(60, RouteDisplayLatency.from(measured, 60, 1000, 42, 2000).directMs)
        for (type in listOf("Direct", "Reject", "Dns")) {
            val hidden = RouteLatencyLabel.from(false, 60, "tcp", "measured", type)
            val display = RouteDisplayLatency.from(hidden, 60, 1000, 42, 2000)
            assertNull(display.directMs)
            assertNull(display.proxyMs)
            assertFalse(display.needsFallback)
        }
    }

    @Test fun resizingAndPinchingPreservePreferenceAndNeverChangeModeOrSelection() {
        val selected = "JP-02"
        val gate = RouteSelectionGate()
        val gesture = RouteGrid.PinchGesture()
        var preference = RouteGrid.preferred(2)
        gesture.begin(100f)
        preference = checkNotNull(gesture.move(77f))
        assertEquals(3, preference)
        assertEquals(2, RouteGrid.columns(preference, 250f, 1.5f))
        assertEquals(3, RouteGrid.columns(preference, 450f, 1f))
        assertNull(gesture.move(150f))
        // A geometry change alone does not request a new selector write.
        assertNull(gate.latest)
        assertNull(gate.request(0, selected, 1, selected))
        gesture.begin(100f)
        assertEquals(2, gesture.move(125f))
    }
    @Test fun countryFlagsAndTraditionalNamesWorkAndOldPresetPreferencesMigrateExactly() {
        val cases = mapOf(
            RouteRegionPreset.HongKong to listOf("🇭🇰 01", "香港專線"),
            RouteRegionPreset.Japan to listOf("🇯🇵 02", "東京 03"),
            RouteRegionPreset.Singapore to listOf("🇸🇬 03", "獅城 04"),
            RouteRegionPreset.UnitedStates to listOf("🇺🇸 04", "美國 05"),
            RouteRegionPreset.Taiwan to listOf("🇹🇼 05", "臺灣 06"),
            RouteRegionPreset.SouthKorea to listOf("🇰🇷 06", "韓國 07")
        )
        for ((preset, names) in cases) {
            val filter = RouteRegionFilter(preset.pattern)
            assertTrue("Missing preset aliases: $preset", names.all(filter::matches))
            assertEquals(preset.pattern, RouteRegionPreset.canonical(preset.legacyPattern))
            assertEquals(preset.pattern, RouteRegionPreset.canonical(preset.pattern))
        }
        val us = RouteRegionFilter(RouteRegionPreset.UnitedStates.pattern)
        assertFalse(us.matches("Russia 01"))
        assertFalse(us.matches("South America 01"))
        assertFalse(us.matches("Business 01"))
        assertEquals("Custom|🇨🇦", RouteRegionPreset.canonical("Custom|🇨🇦"))
        assertTrue(RouteRegionFilter(RouteRegionPreset.All.pattern).matches("Unknown"))
    }

    @Test fun directoryListsOnlyActualGroupsAndPreservesRealIndicesAndOrder() {
        val groups = listOf("🌐 Google", "智能选择", "AI", "AI", "Telegram", "Google AI", "流媒体")
        val manual = setOf("🌐 Google", "AI", "Google AI", "流媒体")
        val directory = RoutePurpose.directory(groups, manual)
        assertEquals(listOf(0), directory.sections[RoutePurpose.Google])
        assertEquals(listOf(2, 3), directory.sections[RoutePurpose.AI])
        assertEquals(listOf(6), directory.sections[RoutePurpose.Streaming])
        assertEquals(listOf(1, 4, 5), directory.sections[RoutePurpose.Other])
        assertTrue(directory.missingFeatured.isEmpty())
        val indices = directory.sections.values.flatten()
        assertEquals(groups.indices.toList(), indices.sorted())
        assertEquals(indices.size, indices.distinct().size)
        assertTrue(directory.sections.values.all { it == it.sorted() && it.isNotEmpty() })
    }

    @Test fun absentFeaturedPurposesAreHintsNotEmptyOrSyntheticDirectoryRows() {
        val groups = listOf("AI", "Google", "流媒体", "手动线路")
        val result = RoutePurpose.directory(groups, setOf("手动线路"))
        assertEquals(mapOf(RoutePurpose.Other to groups.indices.toList()), result.sections)
        assertEquals(listOf(RoutePurpose.Google, RoutePurpose.AI, RoutePurpose.Streaming), result.missingFeatured)
        val empty = RoutePurpose.directory(emptyList(), emptySet())
        assertTrue(empty.sections.isEmpty())
        assertEquals(result.missingFeatured, empty.missingFeatured)
    }
}
