package com.github.kr328.clash.core.model

import org.junit.Assert.*
import org.junit.Test

class RegionRouteTargetTest {
    private val scope = RegionSourceScope("00000000-0000-0000-0000-000000000001", RouteEngine.GO, "a".repeat(64),
        "select-group", "9".repeat(64))
    private val a = RegionLeaf("Japan1", "b".repeat(64), setOf("JP"), RegionLabelConfidence.UNIQUE, true)
    private val b = RegionLeaf("Japan2", "c".repeat(64), setOf("JP"), RegionLabelConfidence.UNIQUE, true)
    private val c = RegionLeaf("Hong Kong 1", "d".repeat(64), setOf("HK"), RegionLabelConfidence.UNIQUE, true)
    private val ambiguous = RegionLeaf("HK-JP", "e".repeat(64), setOf("HK","JP"), RegionLabelConfidence.AMBIGUOUS, true)
    private val unsupported = RegionLeaf("JP old", "f".repeat(64), setOf("JP"), RegionLabelConfidence.UNIQUE, false)

    private fun event(ctx: RegionRuntimeScope, leaf: RegionLeaf, seq: Long, kind: RegionHealthEvent,
                      sampledAtNanos: Long = seq) = RegionObservation(ctx, leaf.id, seq, sampledAtNanos, kind)

    private fun snapshot(leaves: List<RegionLeaf>, generation: String = "1".repeat(64),
                         source: RegionSourceScope = scope, classifierVersion: Int = 1,
                         originFingerprint: String = "8".repeat(64)) =
        RegionSnapshot(source, generation, originFingerprint, classifierVersion, leaves.flatMap { it.regionIds }.toSet(), leaves)

    @Test fun sameClassifierCatalogueExcludesAmbiguousAndUnsupportedWithoutInventingRegion() {
        val snap = snapshot(listOf(a,b,c,ambiguous,unsupported))
        assertEquals(listOf(a,b), snap.candidates("JP"))
        assertEquals(listOf(c), snap.candidates("HK"))
        val approval = RegionMembershipPlanner.approve(snap,"JP")
        assertEquals(setOf(a.id,b.id), approval.approvedIds)
        assertEquals(RegionMembershipState.READY, RegionMembershipPlanner.prepare(snap,approval).state)
        assertTrue(runCatching { RegionMembershipPlanner.approve(snap,"") }.isFailure)
        assertTrue(runCatching { RegionMembershipPlanner.approve(snap,"US") }.isFailure)
        assertTrue(runCatching { RegionMembershipPlanner.approve(snapshot(listOf(ambiguous)),"JP") }.isFailure)
    }

    @Test fun refreshedCandidatesNeverSilentlyAddOrCrossRegion() {
        val approval = RegionMembershipPlanner.approve(snapshot(listOf(a,b,c)),"JP")
        val changedB = b.copy(fingerprint = "0".repeat(64))
        val newD = b.copy(name="Japan3")
        val next = RegionMembershipPlanner.prepare(snapshot(listOf(a,changedB,newD,c),"2".repeat(64)),approval)
        assertEquals(RegionMembershipState.NEEDS_RESELECT,next.state)
        assertEquals(listOf(a),next.candidates)
        assertEquals(2,next.addedCount);assertEquals(1,next.missingCount)
        assertEquals(RegionMembershipState.NEEDS_RESELECT,RegionMembershipPlanner.prepare(snapshot(listOf(changedB,newD,c)),approval).state)
        val empty = RegionMembershipPlanner.prepare(snapshot(listOf(c)),approval)
        assertEquals(RegionMembershipState.NO_CANDIDATES,empty.state)
        assertTrue(empty.candidates.isEmpty())
    }

    @Test fun sourceEngineAndClassifierChangesCannotBorrowApproval() {
        val approval = RegionMembershipPlanner.approve(snapshot(listOf(a,b,c)),"JP")
        for (snap in listOf(snapshot(listOf(a,b),source=scope.copy(engine=RouteEngine.RUST)),
            snapshot(listOf(a,b),source=scope.copy(source="3".repeat(64))),
            snapshot(listOf(a,b),source=scope.copy(originGroupId="another-group")),
            snapshot(listOf(a,b),source=scope.copy(originGroupIdentity="7".repeat(64))),
            snapshot(listOf(a,b),classifierVersion=2))) {
            val result = RegionMembershipPlanner.prepare(snap,approval)
            assertEquals(RegionMembershipState.SCOPE_CHANGED,result.state)
            assertTrue(result.candidates.isEmpty())
        }
    }

    @Test fun changedOriginFingerprintRequiresConfirmationWithoutExpandingCandidates() {
        val approval = RegionMembershipPlanner.approve(snapshot(listOf(a,b,c)), "JP")
        val next = RegionMembershipPlanner.prepare(snapshot(listOf(a,b,c), originFingerprint="6".repeat(64)), approval)
        assertEquals(RegionMembershipState.NEEDS_RESELECT, next.state)
        assertEquals(listOf(a,b), next.candidates)
        assertEquals(0,next.addedCount)
        assertEquals(0,next.missingCount)
    }

    @Test fun confirmedFailureSwitchesStickyToSameRegionAndAllFailedBlocks() {
        val snap = snapshot(listOf(a,b,c))
        val p = RegionMembershipPlanner.prepare(snap,RegionMembershipPlanner.approve(snap,"JP"))
        val ctx = RegionRuntimeScope(p.memberDigest,"current","net1")
        var state = RegionStickyState.begin(ctx,p)
        assertEquals(a.id,state.selected)
        assertFalse(state.isFreshHealthy(a.id, 1L))
        state = state.observe(event(ctx,b,1,RegionHealthEvent.TRANSPORT_SUCCESS,1L),1L)
        assertEquals(a.id,state.selected) // healthier/faster sibling does not replace current
        state = state.observe(event(ctx,a,1,RegionHealthEvent.PROBE_INCONCLUSIVE,2L),2L)
        assertEquals(a.id,state.selected)
        state = state.observe(event(ctx,a,2,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,3L),3L)
        assertEquals(b.id,state.selected)
        state = state.observe(event(ctx,a,3,RegionHealthEvent.TRANSPORT_SUCCESS,4L),4L)
        assertEquals(b.id,state.selected) // no automatic failback/flap
        state = state.observe(event(ctx,b,2,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,5L),5L)
        assertEquals(a.id,state.selected)
        state = state.observe(event(ctx,a,4,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,6L),6L)
        assertNull(state.selected)
        assertEquals(state,state.observe(event(ctx,c,100,RegionHealthEvent.TRANSPORT_SUCCESS,7L),7L))
        // Only a real in-region recovery may reopen the private target.
        state = state.observe(event(ctx,b,3,RegionHealthEvent.TRANSPORT_SUCCESS,8L),8L)
        assertEquals(b.id,state.selected)
    }

    @Test fun retiredNetworkOrRuntimeEventsAreIgnoredAndSelectionStaysWithinSet() {
        val snap=snapshot(listOf(a,b,c))
        val p=RegionMembershipPlanner.prepare(snap,RegionMembershipPlanner.approve(snap,"JP"))
        val ctx=RegionRuntimeScope(p.memberDigest,"r2","net2")
        var state=RegionStickyState.begin(ctx,p,c.id)
        assertEquals(a.id,state.selected)
        for(old in listOf(ctx.copy(runtimeRevision="r1"),ctx.copy(networkEpoch="net1"))) {
            assertEquals(state,state.observe(event(old,a,10,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,1L),1L))
        }
        state=state.observe(event(ctx,a,10,RegionHealthEvent.TRANSPORT_SUCCESS,2L),2L)
        assertEquals(state,state.observe(event(ctx,a,9,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,3L),3L))
        assertEquals(b.id,RegionStickyState.begin(ctx,p,b.id).selected)
    }

    @Test fun failedInitialMemberNeverFallsBackToUnknownSiblingOrStaleHealth() {
        val snap=snapshot(listOf(a,b,c))
        val p=RegionMembershipPlanner.prepare(snap,RegionMembershipPlanner.approve(snap,"JP"))
        val ctx=RegionRuntimeScope(p.memberDigest,"r","n")
        val initial=RegionStickyState.begin(ctx,p)
        val unknownSibling = initial.observe(event(ctx,a,1,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,1L),1L)
        assertNull(unknownSibling.selected)
        assertEquals(RegionHealth.UNKNOWN,unknownSibling.health.getValue(b.id).value)
        val ttl = RegionStickyState.HEALTH_TTL_NANOS
        var state=initial.observe(event(ctx,b,1,RegionHealthEvent.TRANSPORT_SUCCESS,1L),1L)
        assertTrue(state.isFreshHealthy(b.id,1L+ttl))
        assertFalse(state.isFreshHealthy(b.id,2L+ttl))
        // An inconclusive sample cannot refresh success evidence.
        state=state.observe(event(ctx,b,2,RegionHealthEvent.PROBE_INCONCLUSIVE,ttl),ttl)
        assertEquals(1L,state.health.getValue(b.id).confirmedAtNanos)
        state=state.observe(event(ctx,a,1,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,ttl+2L),ttl+2L)
        assertNull(state.selected)
        state=state.observe(event(ctx,b,3,RegionHealthEvent.PROBE_INCONCLUSIVE,ttl+3L),ttl+3L)
        assertNull(state.selected)
        state=state.observe(event(ctx,b,4,RegionHealthEvent.TRANSPORT_SUCCESS,ttl+4L),ttl+4L)
        assertEquals(b.id,state.selected)
    }

    @Test fun samplesMustBeCurrentMonotonicAndSequenceScoped() {
        val snap=snapshot(listOf(a,b,c))
        val p=RegionMembershipPlanner.prepare(snap,RegionMembershipPlanner.approve(snap,"JP"))
        val ctx=RegionRuntimeScope(p.memberDigest,"r","n")
        val t=RegionStickyState.HEALTH_TTL_NANOS + 200
        val state=RegionStickyState.begin(ctx,p).observe(event(ctx,a,10,RegionHealthEvent.TRANSPORT_SUCCESS,t),t)
        for ((bad,now) in listOf(
            event(ctx,a,11,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,t-1) to (t+1),
            event(ctx,a,10,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,t+1) to (t+1),
            event(ctx,a,11,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE,t+2) to (t+1),
            event(ctx,b,1,RegionHealthEvent.TRANSPORT_SUCCESS,1) to t,
            event(ctx,b,1,RegionHealthEvent.TRANSPORT_SUCCESS,t-1) to (t-1),
            event(ctx,b,1,RegionHealthEvent.TRANSPORT_SUCCESS,-1) to t,
            event(ctx,b,1,RegionHealthEvent.TRANSPORT_SUCCESS,t) to -1L,
            event(ctx.copy(networkEpoch="old"),b,1,RegionHealthEvent.TRANSPORT_SUCCESS,t) to t
        )) assertSame(state,state.observe(bad,now))
        assertFalse(state.isFreshHealthy(a.id,t-1))
        val fresh=state.observe(event(ctx,b,1,RegionHealthEvent.TRANSPORT_SUCCESS,t+1),t+1)
        assertTrue(fresh.isFreshHealthy(b.id,t+1))
    }

    @Test fun ambiguousShortWordsForgedLabelsAndNonIsoCodesCannotAuthorizeRegion() {
        val lowerUs = RegionLeaf("contact us", "3".repeat(64), setOf("US"), RegionLabelConfidence.UNIQUE,true)
        val forged = RegionLeaf("Hong Kong 1", "4".repeat(64), setOf("JP"),RegionLabelConfidence.UNIQUE,true)
        val forgedAmbiguous = ambiguous.copy(regionIds=setOf("JP"),confidence=RegionLabelConfidence.UNIQUE)
        val marked = RegionLeaf("US-01", "5".repeat(64), setOf("US"),RegionLabelConfidence.UNIQUE,true)
        assertTrue(runCatching { RegionLeaf("Unknown", "5".repeat(64), setOf("ZZ"),RegionLabelConfidence.UNIQUE,true) }.isFailure)
        val snap=snapshot(listOf(lowerUs,forged,forgedAmbiguous,marked,a))
        assertEquals(listOf(marked),snap.candidates("US"))
        assertEquals(listOf(a),snap.candidates("JP"))
    }

    @Test fun trustedInputCollectionsAreDefensiveAndOriginOrderOnly() {
        val mutableIds=linkedSetOf("JP")
        val copiedLeaf=a.copy(regionIds=mutableIds)
        mutableIds.clear()
        assertEquals(setOf("JP"),copiedLeaf.regionIds)
        assertTrue(runCatching { (copiedLeaf.regionIds as MutableSet).clear() }.isFailure)
        val leaves=mutableListOf(b,c,copiedLeaf)
        val actualIds=linkedSetOf("JP","HK")
        val snap=RegionSnapshot(scope,"1".repeat(64),"8".repeat(64),1,actualIds,leaves)
        leaves.reverse(); actualIds.clear()
        assertEquals(listOf(b,c,copiedLeaf),snap.leaves)
        assertEquals(setOf("JP","HK"),snap.regionIds)
        val approval=RegionMembershipPlanner.approve(snap,"JP")
        assertTrue(runCatching { (approval.approvedIds as MutableSet).clear() }.isFailure)
        val membership=RegionMembershipPlanner.prepare(snap,approval)
        assertEquals(listOf(b,copiedLeaf),membership.candidates)
        assertTrue(runCatching { (membership.candidates as MutableList).clear() }.isFailure)
        val state=RegionStickyState.begin(RegionRuntimeScope(membership.memberDigest,"r","n"),membership)
        assertEquals(b.id,state.selected)
        assertTrue(runCatching { (state.health as MutableMap).clear() }.isFailure)
        assertTrue(runCatching { (state.orderedIds as MutableList).clear() }.isFailure)
        val changed=RegionMembershipPlanner.prepare(snapshot(listOf(copiedLeaf,b,c),
            originFingerprint="9".repeat(64)),approval)
        assertEquals(RegionMembershipState.NEEDS_RESELECT,changed.state)
        assertEquals(listOf(copiedLeaf,b),changed.candidates)
        assertNotEquals(membership.memberDigest,changed.memberDigest)
    }

    @Test fun noCandidateBlocksWithoutCreatingAnAlternativeAndLimitsAreExplicit() {
        val approval=RegionMembershipPlanner.approve(snapshot(listOf(a)),"JP")
        val empty=RegionMembershipPlanner.prepare(snapshot(listOf(c)),approval)
        assertNull(RegionStickyState.begin(RegionRuntimeScope(empty.memberDigest,"r","n"),empty).selected)
        val many=(0 until 4096).map { a.copy(name="Japan-$it") }
        val snap=snapshot(many)
        val prepared=RegionMembershipPlanner.prepare(snap,RegionMembershipPlanner.approve(snap,"JP"))
        assertEquals(4096,prepared.candidates.size)
        assertTrue(runCatching{snapshot(many+a)}.isFailure)
        assertTrue(runCatching{snapshot(listOf(a,a))}.isFailure)
        assertTrue(runCatching{RouteTarget.Fixed("DIRECT","a".repeat(64),FixedRouteKind.LEAF)}.isFailure)
        assertEquals("Old (node)", RouteTarget.Fixed("Old (node)", "", FixedRouteKind.LEGACY_EXACT).name)
        assertTrue(runCatching { RouteTarget.Fixed("Old (node)", "", FixedRouteKind.LEAF) }.isFailure)
    }
}
