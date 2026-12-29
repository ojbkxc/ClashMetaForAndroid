package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.*
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.PRIVATE_ADAPTER
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Node
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Graph
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Rule
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Pick
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Capabilities
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Readback
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Plan
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Evidence
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.EvidenceProducer
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Settlement
import com.github.kr328.clash.core.rust.RustRegionPrivateContract.Session
import org.junit.Assert.*
import org.junit.Test

class RustRegionPrivateContractTest {
    private fun hash(n: Int) = "%064x".format(n)
    private fun leaf(name: String, n: Int, code: String = "JP") =
        RegionLeaf(name, hash(n), setOf(code), RegionLabelConfidence.UNIQUE, true)
    private val jpA = leaf("Japan-A", 11)
    private val jpB = leaf("Japan-B", 12)
    private val us = leaf("United States-A", 13, "US")
    private val origin = RegionSourceScope("00000000-0000-0000-0000-000000000001",
        RouteEngine.RUST, hash(1), "Origin", hash(2))
    private val snapshot = RegionSnapshot(origin, hash(3), hash(4), 1, setOf("JP", "US"), listOf(jpA,jpB,us))
    private val approval = RegionMembershipPlanner.approve(snapshot,"JP")
    private val membership = RegionMembershipPlanner.prepare(snapshot,approval)
    private val scope = RegionRuntimeScope(membership.memberDigest, "runtime-1", "network-1")
    private val privateName = "__lxseek_region_" + approval.approvalId
    private fun nativeLeaf(p: RegionLeaf) = Node("Socks5", null, p.fingerprint, "", false, false)
    private fun group(members: List<String>, fingerprint: String? = null) =
        Node("Selector", members, fingerprint, "", false, true)
    private val public = Graph(linkedMapOf(
        "DIRECT" to Node("Direct",null,null,"",false,false),
        "REJECT" to Node("Reject",null,null,"",false,false),
        jpA.name to nativeLeaf(jpA), jpB.name to nativeLeaf(jpB), us.name to nativeLeaf(us),
        "Origin" to group(listOf(jpA.name,jpB.name,us.name),snapshot.originGroupFingerprint),
        "GLOBAL" to group(listOf("Origin","DIRECT","REJECT",jpA.name,jpB.name,us.name)),
    ), "Origin")
    private val authored = listOf(Rule("Domain","author.test","DIRECT"), Rule("Match","","Origin"))
    private val supplement = listOf(Rule("DomainSuffix","fixture.test",privateName))
    private val capabilities = Capabilities(true,true,true,true,true)
    private fun plan(graph: Graph = public, original: List<Rule> = authored, extra: List<Rule> = supplement) =
        Plan.prepare(approval,snapshot,scope,hash(6),hash(5),graph,original,extra)
    private fun live(p: Plan = plan(), choice: Pick = p.initial, revision: Long = 1,
                     lastRequest: Long? = if (revision == 1L) null else revision - 1,
                     appliedAt: Long? = if (revision == 1L) null else revision + 9L) = Readback(
        p.scope,p.sourceIdentity,p.sourceConfigDigest,p.runtimeDigest,"rule",capabilities,true,true,
        Graph(p.graph.nodes + (p.privateName to Node(PRIVATE_ADAPTER,p.members,null,"",true,false)),
            p.graph.globalDefault),p.graph.nodes.filterValues { it.members != null }.mapValues { it.value.members!!.firstOrNull() },
            p.rules,revision,lastRequest,appliedAt,choice)
    private fun event(member: RegionLeaf, seq: Long, kind: RegionHealthEvent,
                      producer: EvidenceProducer = EvidenceProducer.NativeAttributedTransport,
                      runtime: RegionRuntimeScope = scope, time: Long = 10L) =
        Evidence(RegionObservation(runtime,member.id,seq,time,kind),producer)

    @Test fun currentPreviewAndOrdinaryHiddenSelectorCannotClaimInstallation() {
        val p=plan()
        val actual=live(p)
        assertNull(Session.open(p,actual.copy(capabilities=Capabilities.Unavailable)))
        val ordinary=actual.graph.copy(nodes=actual.graph.nodes + (p.privateName to group(p.members)))
        assertNull(Session.open(p,actual.copy(graph=ordinary)))
        val publicMutable=actual.graph.copy(nodes=actual.graph.nodes + (p.privateName to
            actual.graph.nodes.getValue(p.privateName).copy(publicSelectionWritable=true)))
        assertNull(Session.open(p,actual.copy(graph=publicMutable)))
        assertNull(Session.open(p,actual.copy(mode="global")))
        assertNull(Session.open(p,actual.copy(authenticatedSameInstance=false)))
        assertNull(Session.open(p,actual.copy(revision=2,lastMutationRequestId=1)))
    }

    @Test fun globalDefaultMembershipAndEveryPublicGroupRemainExact() {
        val p=plan(); val r=live(p)
        val global=r.graph.nodes.getValue("GLOBAL")
        val originRow=r.graph.nodes.getValue("Origin")
        val variants=listOf(
            r.graph.copy(globalDefault=p.privateName),
            r.graph.copy(nodes=r.graph.nodes + ("GLOBAL" to global.copy(members=global.members!! + p.privateName))),
            r.graph.copy(nodes=r.graph.nodes + ("GLOBAL" to global.copy(members=global.members!!.reversed()))),
            r.graph.copy(nodes=r.graph.nodes + ("Origin" to originRow.copy(members=originRow.members!! + p.privateName))),
            r.graph.copy(nodes=r.graph.nodes + ("Origin" to originRow.copy(members=listOf(jpB.name)))),
            r.graph.copy(nodes=r.graph.nodes + ("foreign" to nativeLeaf(us))),
            r.graph.copy(nodes=r.graph.nodes + (jpA.name to nativeLeaf(jpA).copy(staticFingerprint=hash(77)))),
            r.graph.copy(nodes=r.graph.nodes + (p.privateName to r.graph.nodes.getValue(p.privateName).copy(members=listOf(us.name)))),
        )
        assertNotNull(Session.open(p,r))
        for (graph in variants) assertNull(Session.open(p,r.copy(graph=graph)))
        assertNull(Session.open(p,r.copy(completeGraph=false)))
        assertNull(Session.open(p,r.copy(publicCurrent=r.publicCurrent + ("GLOBAL" to p.privateName))))
        assertNull(Session.open(p,r.copy(publicCurrent=r.publicCurrent + ("Origin" to p.privateName))))
        assertNull(Session.open(p,r.copy(publicCurrent=r.publicCurrent - "GLOBAL")))
        assertNull(Session.open(p,r.copy(sourceIdentity=hash(99))))
        assertNull(Session.open(p,r.copy(sourceConfigDigest=hash(99))))
        assertNull(Session.open(p,r.copy(runtimeDigest=hash(99))))
    }

    @Test fun authoredRulePriorityAndFinalMatchReadbackCannotShift() {
        val p=plan(); val r=live(p)
        assertEquals(listOf(authored.first(),supplement.single(),authored.last()),r.rules)
        assertNull(Session.open(p,r.copy(rules=r.rules.reversed())))
        assertNull(Session.open(p,r.copy(rules=listOf(supplement.single(),authored.first(),authored.last()))))
        assertNull(Session.open(p,r.copy(rules=r.rules.dropLast(1)+Rule("Match","",p.privateName))))
        assertNull(Session.open(p,r.copy(rules=r.rules.mapIndexed{ i,v -> if (i==1) v.copy(disabled=true) else v })))
        assertThrows(IllegalArgumentException::class.java) {
            plan(original=listOf(Rule("Match","",privateName)))
        }
    }

    @Test fun sourceFingerprintAndOriginMembershipRequiredNotNameEquality() {
        assertThrows(IllegalArgumentException::class.java) {
            plan(graph=public.copy(nodes=public.nodes + (jpB.name to nativeLeaf(jpB).copy(staticFingerprint=hash(90)))))
        }
        assertThrows(IllegalArgumentException::class.java) {
            plan(graph=public.copy(nodes=public.nodes + ("Origin" to group(listOf(jpA.name),snapshot.originGroupFingerprint))))
        }
        assertThrows(IllegalArgumentException::class.java) {
            plan(graph=public.copy(nodes=public.nodes + ("Origin" to
                group(listOf(jpB.name,jpA.name,us.name),snapshot.originGroupFingerprint))))
        }
        assertThrows(IllegalArgumentException::class.java) {
            plan(graph=public.copy(nodes=public.nodes + (privateName to group(listOf(jpA.name)))))
        }
        val changed=snapshot.copy(leaves=listOf(jpA,jpB.copy(fingerprint=hash(77)),us))
        val filtered=RegionMembershipPlanner.prepare(changed,approval)
        assertEquals(listOf(jpA.id),filtered.candidates.map { it.id })
    }

    @Test fun urlTestsHistoryStaleOtherNetworkAndInconclusiveNeverTriggerFailover() {
        val p=plan(); val s=Session.open(p,live(p))!!
        val failed=RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE
        for (producer in listOf(EvidenceProducer.GenericUrlTest,EvidenceProducer.CachedHistory,EvidenceProducer.Unknown))
            assertNull(s.observe(event(jpA,1,failed,producer),11L))
        assertNull(s.observe(event(jpA,1,failed,runtime=scope.copy(networkEpoch="network-2")),11L))
        assertNull(s.observe(event(jpA,1,failed,time=10),15_000_000_011L))
        assertNull(s.observe(event(jpA,1,RegionHealthEvent.PROBE_INCONCLUSIVE),11L))
        assertEquals(Pick.Member(jpA.id),s.confirmedPick())
        assertNull(s.observe(event(jpA,1,failed),11L)) // stale sequence
    }

    @Test fun selectedChangesOnlyAfterNativePrivateCASAndFullReadback() {
        val p=plan(); val original=live(p); val s=Session.open(p,original)!!
        assertNull(s.observe(event(jpB,1,RegionHealthEvent.TRANSPORT_SUCCESS),10L))
        val change=s.observe(event(jpA,1,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE),11L)!!
        assertEquals(Pick.Member(jpA.id),change.expectedPick)
        assertEquals(Pick.Member(jpB.id),change.nextPick)
        assertNull(s.confirmedPick())
        assertTrue(s.admitOnce(change,original,11L))
        assertFalse(s.admitOnce(change,original,11L))
        assertFalse(s.settle(change,Settlement.Unknown,false,null))
        assertNull(s.confirmedPick())
        assertNull(s.observe(event(jpB,2,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE),12L))
        assertTrue(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,2)))
        assertEquals(Pick.Member(jpB.id),s.confirmedPick())
        assertFalse(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,2)))
        // First node regaining transport is NOT a reason to switch back.
        assertNull(s.observe(event(jpA,2,RegionHealthEvent.TRANSPORT_SUCCESS),12L))
        assertEquals(Pick.Member(jpB.id),s.confirmedPick())
    }

    @Test fun allConfirmedFailedRequiresExplicitBlockThenSameRegionRecovery() {
        val p=plan(); val s=Session.open(p,live(p))!!
        assertNull(s.observe(event(jpB,1,RegionHealthEvent.TRANSPORT_SUCCESS),10L))
        val first=s.observe(event(jpA,1,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE),11L)!!
        assertTrue(s.admitOnce(first,live(p),11L))
        assertTrue(s.settle(first,Settlement.Applied,true,live(p,first.nextPick,2)))
        val block=s.observe(event(jpB,2,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE),11L)!!
        assertEquals(Pick.Block,block.nextPick)
        assertTrue(s.admitOnce(block,live(p,first.nextPick,2),11L))
        assertTrue(s.settle(block,Settlement.Applied,true,live(p,Pick.Block,3,appliedAt=11L)))
        assertEquals(Pick.Block,s.confirmedPick())
        assertNull(s.observe(event(us,2,RegionHealthEvent.TRANSPORT_SUCCESS),12L))
        val recovery=s.observe(event(jpA,2,RegionHealthEvent.TRANSPORT_SUCCESS),12L)!!
        assertEquals(Pick.Member(jpA.id),recovery.nextPick)
        assertTrue(s.admitOnce(recovery,live(p,Pick.Block,3,appliedAt=11L),12L))
        assertTrue(s.settle(recovery,Settlement.Applied,true,live(p,recovery.nextPick,4)))
        assertEquals(Pick.Member(jpA.id),s.confirmedPick())
    }

    @Test fun revisionMismatchUnadmittedAppliedAndRetiredEventsDoNotCreateSuccess() {
        val p=plan()
        val original=live(p)
        val failed=event(jpA,1,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE)
        var s=Session.open(p,original)!!
        var change=s.observe(failed,11L)!!
        assertFalse(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,2)))
        assertNull(s.confirmedPick())
        s=Session.open(p,original)!!
        change=s.observe(failed,11L)!!
        assertFalse(s.admitOnce(change,original.copy(revision=2),11L))
        assertNull(s.confirmedPick())
        s=Session.open(p,original)!!
        change=s.observe(failed,11L)!!
        assertTrue(s.admitOnce(change,original,11L))
        assertFalse(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,3)))
        assertNull(s.confirmedPick())
        s=Session.open(p,original)!!
        change=s.observe(failed,11L)!!
        assertTrue(s.admitOnce(change,original,11L))
        // Matching new state/version from a different operation is not our receipt.
        assertFalse(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,2,lastRequest=99L)))
        assertNull(s.confirmedPick())
        s=Session.open(p,original)!!
        change=s.observe(failed,11L)!!
        s.retire()
        assertFalse(s.admitOnce(change,original,11L))
        assertFalse(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,2)))
    }

    @Test fun definitiveNotAppliedRequiresOldExactReadbackFreshEvidenceAndNewRequestId() {
        val p=plan(); val original=live(p); val s=Session.open(p,original)!!
        val failed=event(jpA,1,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE)
        val first=s.observe(failed,11L)!!
        assertTrue(s.admitOnce(first,original,11L))
        assertFalse(s.settle(first,Settlement.NotApplied,false,original))
        assertNull(s.confirmedPick())
        assertTrue(s.settle(first,Settlement.NotApplied,true,original))
        assertEquals(Pick.Member(jpA.id),s.confirmedPick())
        assertNull(s.observe(failed,12L))
        val second=s.observe(event(jpA,2,RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE),12L)!!
        assertNotEquals(first.requestId,second.requestId)
        assertFalse(s.settle(first,Settlement.Applied,true,live(p,first.nextPick,2)))
        assertTrue(s.admitOnce(second,original,12L))
        assertTrue(s.settle(second,Settlement.Applied,true,live(p,second.nextPick,2,lastRequest=second.requestId,appliedAt=12L)))
    }

    @Test fun failedCurrentDoesNotChooseUnknownOrExpiredSuccessEvenAfterInconclusive() {
        val p=plan(); val original=live(p)
        val ttl=RegionStickyState.HEALTH_TTL_NANOS
        val failure=RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE
        var s=Session.open(p,original)!!
        assertEquals(Pick.Member(jpA.id),s.confirmedPick())
        assertEquals(Pick.Block,s.observe(event(jpA,1,failure),11L)!!.nextPick)
        s=Session.open(p,original)!!
        assertNull(s.observe(event(jpB,1,RegionHealthEvent.TRANSPORT_SUCCESS,time=1L),1L))
        assertNull(s.observe(event(jpB,2,RegionHealthEvent.PROBE_INCONCLUSIVE,time=ttl),ttl))
        // Current remains selected without confirmed failure, even with
        // a successful sibling. Its prior success has now expired.
        assertEquals(Pick.Member(jpA.id),s.confirmedPick())
        val now=ttl+2
        val block=s.observe(event(jpA,1,failure,time=now),now)!!
        assertEquals(Pick.Block,block.nextPick)
        assertTrue(s.admitOnce(block,original,now))
        assertTrue(s.settle(block,Settlement.Applied,true,live(p,Pick.Block,2,appliedAt=now)))
        assertNull(s.observe(event(jpB,3,RegionHealthEvent.PROBE_INCONCLUSIVE,time=now),now))
        assertNull(s.observe(event(jpB,4,RegionHealthEvent.TRANSPORT_SUCCESS,time=1L),now))
        assertNull(s.observe(event(jpB,4,RegionHealthEvent.TRANSPORT_SUCCESS,time=now+1),now))
        assertEquals(Pick.Block,s.confirmedPick())
        // The expired/future observations did not consume sequence 4.
        val next=s.observe(event(jpB,4,RegionHealthEvent.TRANSPORT_SUCCESS,time=now),now)!!
        assertEquals(Pick.Member(jpB.id),next.nextPick)
    }

    @Test fun expiredProposalCannotBeAdmittedAndOldEvidenceCannotReopen() {
        val p=plan(); val original=live(p); val s=Session.open(p,original)!!
        val ttl=RegionStickyState.HEALTH_TTL_NANOS
        val failure=RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE
        assertNull(s.observe(event(jpB,1,RegionHealthEvent.TRANSPORT_SUCCESS,time=1L),1L))
        val now=ttl+1
        val change=s.observe(event(jpA,8,failure,time=now),now)!!
        assertEquals(Pick.Member(jpB.id),change.nextPick)
        assertEquals(now,change.validUntilNanos)
        assertEquals(1L,change.targetConfirmedAtNanos)
        assertEquals(1L,change.targetEvidenceSequence)
        // Local admission beyond the target's confirmation expiry must
        // not reach native CAS. Require a new failure observation.
        assertFalse(s.admitOnce(change,original,now+1))
        assertEquals(Pick.Member(jpA.id),s.confirmedPick())
        assertNull(s.observe(event(jpA,8,failure,time=now),now+1))
        assertNull(s.observe(event(jpA,9,failure,time=now-1),now+1))
        val block=s.observe(event(jpA,9,failure,time=now+1),now+1)!!
        assertEquals(Pick.Block,block.nextPick)
        assertTrue(s.admitOnce(block,original,now+1))
    }

    @Test fun nativeReadbackCannotClaimMutationAppliedAfterDeadlineOrBeforeAdmission() {
        val p=plan(); val original=live(p)
        val ttl=RegionStickyState.HEALTH_TTL_NANOS
        val failure=RegionHealthEvent.CONFIRMED_TRANSPORT_FAILURE
        for (appliedAt in listOf<Long?>(null, ttl, ttl+2)) {
            val s=Session.open(p,original)!!
            assertNull(s.observe(event(jpB,1,RegionHealthEvent.TRANSPORT_SUCCESS,time=1L),1L))
            val now=ttl+1
            val change=s.observe(event(jpA,1,failure,time=now),now)!!
            assertTrue(s.admitOnce(change,original,now))
            assertFalse(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,2,appliedAt=appliedAt)))
            assertNull(s.confirmedPick())
        }
        val s=Session.open(p,original)!!
        assertNull(s.observe(event(jpB,1,RegionHealthEvent.TRANSPORT_SUCCESS,time=1L),1L))
        val now=ttl+1
        val change=s.observe(event(jpA,1,failure,time=now),now)!!
        assertTrue(s.admitOnce(change,original,now))
        assertTrue(s.settle(change,Settlement.Applied,true,live(p,change.nextPick,2,appliedAt=now)))
        assertEquals(Pick.Member(jpB.id),s.confirmedPick())
    }

    @Test fun refreshedSourceConfigDigestAndEmptyApprovedSetExplicitlyBlock() {
        val refreshed = snapshot.copy(generation=hash(101),originGroupFingerprint=hash(102),
            leaves=listOf(jpA.copy(fingerprint=hash(103)),jpB.copy(fingerprint=hash(104)),us))
        val filtered=RegionMembershipPlanner.prepare(refreshed,approval)
        assertEquals(RegionMembershipState.NEEDS_RESELECT,filtered.state)
        assertTrue(filtered.candidates.isEmpty())
        val refreshedScope=scope.copy(membershipDigest=filtered.memberDigest,runtimeRevision="runtime-2")
        val updatedGraph=public.copy(nodes=public.nodes +
            (jpA.name to nativeLeaf(refreshed.leaves[0])) +
            (jpB.name to nativeLeaf(refreshed.leaves[1])) +
            ("Origin" to group(listOf(jpA.name,jpB.name,us.name),refreshed.originGroupFingerprint)))
        val p=Plan.prepare(approval,refreshed,refreshedScope,hash(105),hash(106),updatedGraph,authored,supplement)
        assertEquals(Pick.Block,p.initial)
        assertEquals(approval.scope.source,p.sourceIdentity)
        assertEquals(hash(105),p.sourceConfigDigest)
        assertTrue(p.members.isEmpty())
        assertEquals(Pick.Block,Session.open(p,live(p))!!.confirmedPick())
        assertNull(Session.open(p,live(p).copy(sourceConfigDigest=hash(6))))
    }
}
