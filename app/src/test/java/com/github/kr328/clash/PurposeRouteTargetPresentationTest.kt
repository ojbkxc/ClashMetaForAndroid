package com.github.kr328.clash

import com.github.kr328.clash.design.model.*

import com.github.kr328.clash.common.region.RouteRegionCatalog
import com.github.kr328.clash.common.region.RouteRegionPreset as SharedRouteRegionPreset
import org.junit.Assert.*
import org.junit.Test

class PurposeRouteTargetPresentationTest {
    private val scope = PurposePickerScope("profile", "revision", "generation", "actual-directory")
    private val names = listOf("美国洛杉矶1", "美国洛杉矶2", "香港1", "日本1", "🇩🇪 Frankfurt 1",
        "日本-美国", "unknown 1", "美国洛杉矶1")
    private fun hash(n: Int) = n.toString(16).padStart(64, '0')
    private fun node(id: String, n: Int) = PurposeTargetRef(PurposeRouteTargetKind.FixedLeaf, id, hash(n))
    private fun group(id: String, n: Int) = PurposeTargetRef(PurposeRouteTargetKind.ExistingGroup, id, hash(n))
    private fun region(code: String, n: Int = 50) = PurposeTargetRef(PurposeRouteTargetKind.RegionFailover, code, hash(n))
    private val us1 = PurposeFixedOffer(node("node-us-1", 1), "美国洛杉矶1", true)
    private val us2 = PurposeFixedOffer(node("node-us-2", 2), "美国洛杉矶2", true)
    private val hk = PurposeFixedOffer(node("node-hk", 3), "香港1", true)
    private val jp = PurposeFixedOffer(node("node-jp", 4), "日本1", true)
    private val ag = PurposeFixedOffer(group("node-us-1", 5), "美国洛杉矶1", true)
    private val other = PurposeFixedOffer(node("node-other", 6), "新加坡1", true)
    private val ambiguous = PurposeFixedOffer(node("node-ambiguous",7), "日本-美国", true)
    private val unknown = PurposeFixedOffer(node("node-unknown",8), "unknown 1", true)
    private val offers = listOf(us1, us2, hk, jp, ag, other, ambiguous, unknown)
    private val usAuto = PurposeRegionOffer(region("US"), 2, true)
    private val hkAuto = PurposeRegionOffer(region("HK"), 1, true)
    private val jpAuto = PurposeRegionOffer(region("JP"), 0, false)
    private val autoOffers = listOf(usAuto, hkAuto, jpAuto)
    private fun receipt(
        leaves: List<String>? = names,
        fixed: List<PurposeFixedOffer> = offers,
        regions: List<PurposeRegionOffer> = autoOffers,
        saved: PurposeSavedTarget? = null,
        observed: PurposeObservedLeaf? = null,
        allow: Boolean = true,
        restore: Boolean = true,
        context: PurposePickerScope = scope,
        inherit: Boolean = false,
    ) = PurposePickerReceipt(context, allow, restore, leaves, fixed, regions, saved, inherit, observed)

    private fun presentation(r: PurposePickerReceipt = receipt()) =
        PurposeRouteTargetPresentation(r) { pattern -> "same-proxy:$pattern" }
    private fun us(r: PurposeRouteTargetPresentation) =
        r.rows(SharedRouteRegionPreset.UnitedStates.pattern).single { it.kind == PurposeTargetRowKind.RegionFailover }

    @Test fun exactOuterRegionKeysOrderAndCountsNoSecondCountryList() {
        val p = presentation()
        val expected = RouteRegionCatalog.build(names)!!.browseCountsByPattern()
        assertEquals(expected.entries.map { it.key to it.value }, p.chips.map { it.pattern to it.count })
        assertTrue(p.chips.all { it.label == "same-proxy:${it.pattern}" })
        assertEquals("", p.filter("not a region"))
        assertEquals(SharedRouteRegionPreset.Japan.pattern, p.filter(SharedRouteRegionPreset.Japan.legacyPattern))
        assertEquals("JP", SharedRouteRegionPreset.regionIdForPattern(SharedRouteRegionPreset.Japan.pattern))
        assertEquals("DE", SharedRouteRegionPreset.regionIdForPattern("🇩🇪"))
        assertEquals("🇩🇪", SharedRouteRegionPreset.patternForRegionId("DE"))
        assertNull(SharedRouteRegionPreset.regionIdForPattern(""))
        assertNull(SharedRouteRegionPreset.patternForRegionId("ZZ"))
    }

    @Test fun chipSelectionOnlyFiltersFixedLeavesAutoIsSeparateTypedAction() {
        val r = receipt()
        val p = presentation(r)
        val filtered = p.rows(SharedRouteRegionPreset.UnitedStates.pattern)
        assertEquals(listOf(us1.ref, us2.ref, ambiguous.ref), filtered.filter { it.kind == PurposeTargetRowKind.FixedNode }.map { it.target })
        assertTrue(filtered.none { it.kind == PurposeTargetRowKind.ExistingGroup })
        assertEquals(PurposeRouteTargetKind.RegionFailover, us(p).target?.kind)
        assertEquals(2, us(p).eligibleCount)
        assertEquals(RouteRegionCatalog.build(names)!!.browseCountsByPattern().getValue(SharedRouteRegionPreset.UnitedStates.pattern), us(p).classifiedCount)
        assertEquals(PurposePickerAction.Select(usAuto.ref), p.action(us(p), r))
        assertEquals(PurposePickerAction.Select(us1.ref), p.action(filtered.first { it.target == us1.ref }, r))
        assertFalse(p.rows().any { it.target == other.ref })
        assertTrue(p.rows().any { it.target == ag.ref }) // same label/id but different target kind
        assertTrue(p.rows().any { it.target == ambiguous.ref })
        assertTrue(p.rows().any { it.target == unknown.ref })
        assertTrue(filtered.any { it.target == ambiguous.ref && it.enabled })
        assertTrue(filtered.none { it.target == unknown.ref })
        assertNull(p.action(filtered.first { it.target == us1.ref }.copy(target = hk.ref, enabled = false), r))
    }

    @Test fun unknownRegionOfferNeverInventedOrSentAsGroupString() {
        val r = receipt(regions = emptyList())
        val p = presentation(r)
        val auto = us(p)
        assertNull(auto.target)
        assertFalse(auto.enabled)
        assertEquals(PurposeTargetState.Unsupported, auto.state)
        assertNull(p.action(auto.copy(enabled = true), r))
        val invalid = presentation(receipt(regions = listOf(usAuto.copy(candidateCount = 100))))
        assertFalse(us(invalid).enabled)
        assertNull(us(invalid).eligibleCount)
        val legacy = presentation(receipt(leaves = null))
        assertTrue(legacy.chips.isEmpty())
        assertTrue(legacy.rows().none { it.kind == PurposeTargetRowKind.RegionFailover })
        assertTrue(legacy.rows().any { it.target == us1.ref })
    }

    @Test fun noCandidatesNoAvailableAndPendingAreDifferentAndNoWrongRegionFallback() {
        val noCandidates = presentation()
            .rows(SharedRouteRegionPreset.Japan.pattern).single { it.kind == PurposeTargetRowKind.RegionFailover }
        assertEquals(0, noCandidates.eligibleCount)
        assertFalse(noCandidates.enabled)
        assertEquals(PurposeTargetState.NoCandidates, noCandidates.state)
        for (state in listOf(PurposeTargetState.NoAvailable, PurposeTargetState.Blocked, PurposeTargetState.SavedPending, PurposeTargetState.Inactive)) {
            val saved = PurposeSavedTarget(usAuto.ref, null, state)
            val p = presentation(receipt(saved = saved))
            assertEquals(state, us(p).state)
            assertTrue(us(p).chosen)
            assertNull(us(p).actualSelectedLeaf)
            assertFalse(us(p).enabled) // same saved policy is not a new write
        }
    }

    @Test fun actualLeafOnlyFromExactScopedLoadedReceiptAndNotFromFilter() {
        val saved = PurposeSavedTarget(usAuto.ref, null, PurposeTargetState.Loaded)
        val observed = PurposeObservedLeaf(scope, usAuto.ref, "美国洛杉矶2")
        assertEquals("美国洛杉矶2", us(presentation(receipt(saved = saved, observed = observed))).actualSelectedLeaf)
        for (bad in listOf(observed.copy(scope = scope.copy(generation = "other")),
            observed.copy(target = hkAuto.ref), observed.copy(displayName = "a\u0000b"))) {
            assertNull(us(presentation(receipt(saved = saved, observed = bad))).actualSelectedLeaf)
        }
        val wrongRegion = observed.copy(displayName = "香港1")
        val rejected = us(presentation(receipt(saved = saved, observed = wrongRegion)))
        assertNull(rejected.actualSelectedLeaf)
        assertEquals(PurposeTargetState.Unavailable, rejected.state)
        val pending = saved.copy(state = PurposeTargetState.SavedPending)
        assertNull(us(presentation(receipt(saved = pending, observed = observed))).actualSelectedLeaf)
    }

    @Test fun candidateSetChangedRequiresReconfirmAndMissingSavedRegionCanRestore() {
        val saved = PurposeSavedTarget(region("US", 99), null, PurposeTargetState.Loaded)
        val r = receipt(saved = saved)
        val p = presentation(r)
        assertTrue(us(p).chosen)
        assertTrue(us(p).enabled)
        assertEquals(PurposeTargetState.NeedsReselect, us(p).state)
        assertEquals(PurposePickerAction.Select(usAuto.ref), p.action(us(p), r))
        val missing = receipt(leaves = listOf("香港1"), fixed = listOf(hk),
            regions = listOf(hkAuto), saved = saved)
        val mp = presentation(missing)
        assertTrue(mp.chips.none { it.pattern == SharedRouteRegionPreset.UnitedStates.pattern })
        val historical = mp.rows().single { it.kind == PurposeTargetRowKind.SavedUnavailable }
        assertEquals(PurposeTargetState.NoCandidates, historical.state)
        assertEquals(0, historical.classifiedCount)
        assertFalse(historical.enabled)
        assertEquals(PurposePickerAction.RestoreDefault,
            mp.action(mp.rows().first { it.kind == PurposeTargetRowKind.RestoreDefault }, missing))
    }

    @Test fun restoreOnlyScopeAndReceiptCasCannotAuthorizeFabricatedOrStaleTarget() {
        val saved = PurposeSavedTarget(us1.ref, us1.name, PurposeTargetState.NeedsReselect)
        val r = receipt(saved = saved, allow = false, inherit = true)
        val p = presentation(r)
        assertTrue(p.rows().filter { it.kind != PurposeTargetRowKind.RestoreDefault }.none { it.enabled })
        assertEquals(PurposeTargetState.InheritCategory, p.rows().first().state)
        val restore = p.rows().first()
        assertEquals(PurposePickerAction.RestoreDefault, p.action(restore, r))
        assertNull(p.action(restore, receipt(saved = saved, context = scope.copy(generation = "new"))))
        val edit = receipt()
        val ep = presentation(edit)
        assertNull(ep.action(us(ep), receipt(regions = emptyList())))
        val forged = us(ep).copy(target = region("US", 123))
        assertNull(ep.action(forged, edit))
        assertNull(ep.action(us(ep), receipt(saved = saved)))
    }

    @Test fun searchDoesNotChangeCountsSelectionOrIdentity() {
        val p = presentation()
        val query = p.rows(SharedRouteRegionPreset.UnitedStates.pattern, "洛杉矶2")
        assertEquals(listOf(us2.ref), query.filter { it.kind == PurposeTargetRowKind.FixedNode }.map { it.target })
        assertEquals(RouteRegionCatalog.build(names)!!.browseCountsByPattern().keys.toList(), p.chips.map { it.pattern })
        assertTrue(p.rows(search = "US").any { it.target == usAuto.ref })
        assertTrue(p.rows(search = "does not exist").single().kind == PurposeTargetRowKind.RestoreDefault)
    }

    @Test fun fixtures20_500_4096ActualLeavesUseSameCatalogCountsAndNoExtraTargets() {
        for (n in listOf(20, 500, 4096)) {
            val leaves = List(n) { i -> if (i % 2 == 0) "美国洛杉矶$i" else "日本$i" }
            val fixed = leaves.mapIndexed { i, name -> PurposeFixedOffer(node("fixture-$i", i + 1), name, true) }
            val expected = RouteRegionCatalog.build(leaves)!!.browseCountsByPattern()
            val r = receipt(leaves = leaves, fixed = fixed, regions = listOf(
                PurposeRegionOffer(region("US"), n / 2, true), PurposeRegionOffer(region("JP"), n / 2, true)))
            val p = presentation(r)
            assertEquals(expected.entries.map { it.key to it.value }, p.chips.map { it.pattern to it.count })
            assertEquals(n / 2, p.rows(SharedRouteRegionPreset.UnitedStates.pattern)
                .count { it.kind == PurposeTargetRowKind.FixedNode })
            assertEquals(n / 2, us(p).eligibleCount)
            assertEquals(PurposePickerAction.Select(region("US")), p.action(us(p), r))
        }
    }

    @Test fun ambiguousBrowseCountCannotAuthorizeAutomaticCandidates() {
        val p = presentation()
        val chip = p.chips.single { it.pattern == SharedRouteRegionPreset.UnitedStates.pattern }
        assertEquals(3, chip.count) // two unique + Japan/US ambiguous
        val bad = presentation(receipt(regions = listOf(usAuto.copy(candidateCount = 3))))
        assertFalse(us(bad).enabled)
        assertNull(us(bad).eligibleCount)
        val ambiguousOnly = presentation(receipt(leaves = listOf(ambiguous.name),
            fixed = listOf(ambiguous), regions = listOf(usAuto.copy(candidateCount = 0))))
        assertEquals(1, us(ambiguousOnly).classifiedCount)
        assertEquals(0, us(ambiguousOnly).eligibleCount)
        assertFalse(us(ambiguousOnly).enabled)
        assertTrue(ambiguousOnly.rows(SharedRouteRegionPreset.Japan.pattern)
            .any { it.target == ambiguous.ref && it.enabled })
    }

    @Test fun unsupportedLongDisplayNameRemainsBrowsableButCannotBeSavedWithoutNativeOffer() {
        val longName = "日本" + "n".repeat(300)
        val r = receipt(leaves = listOf(longName), fixed = emptyList(), regions = emptyList())
        val p = presentation(r)
        val row = p.rows(SharedRouteRegionPreset.Japan.pattern).single { it.kind == PurposeTargetRowKind.FixedNode }
        assertEquals(longName, row.label)
        assertNull(row.target)
        assertFalse(row.enabled)
        assertEquals(PurposeTargetState.Unsupported, row.state)
        assertNull(p.action(row.copy(enabled = true, target = jp.ref), r))
        // A separately verified native ID may be short even for a long display
        // name. Never truncate/invent it in the presentation layer.
        val supported = receipt(leaves = listOf(longName), fixed = listOf(jp.copy(name = longName)),
            regions = emptyList())
        val sp = presentation(supported)
        val offered = sp.rows().single { it.kind == PurposeTargetRowKind.FixedNode }
        assertEquals(PurposePickerAction.Select(jp.ref), sp.action(offered, supported))
    }

    @Test fun duplicateTargetOffersAreMalformedRatherThanAmbiguousSelection() {
        assertTrue(runCatching { receipt(fixed = listOf(us1, us1.copy(ref = node(us1.ref.id, 99)))) }.isFailure)
        assertTrue(runCatching { receipt(regions = listOf(usAuto, usAuto.copy(ref = region("US", 99)))) }.isFailure)
    }
}
