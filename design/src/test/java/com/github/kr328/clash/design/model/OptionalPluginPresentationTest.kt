package com.github.kr328.clash.design.model

import com.github.kr328.clash.design.model.OptionalPluginPresentation.*
import org.junit.Assert.*
import org.junit.Test

class OptionalPluginPresentationTest {
    private val owner = "owner_1"
    private val session = "session_1"
    private val id = "blueplanet.ranking-hint"
    private val p = PackageRef(Kind.CoreWasm,Abi.Core1V1,"1.0.0", "a".repeat(64), "b".repeat(64), "fixture-key", listOf(Permission.RankHint), 512)
    private val p2 = p.copy(version = "1.1.0", packSha = "c".repeat(64), manifestSha = "d".repeat(64),
        permissions = listOf(Permission.RankHint, Permission.ReadReviewedStatus),
        requiredPermissions=listOf(Permission.RankHint,Permission.ReadReviewedStatus))
    private fun snapshot(rows: List<Row>, revision: Long = 1, capability: Capability = Capability.Manage,
                         stamp: Stamp = Stamp(revision, revision.toString().padStart(64,'0'))) =
        Snapshot(owner, session, revision, stamp, capability, rows)
    private fun available(pkg: PackageRef = p) = Row(id, Kind.CoreWasm, Catalog(Offer.Install,pkg), null, null,listOf(Action.Install))
    private fun installed(pkg: PackageRef = p, state: Installation = Installation.Installed,
                          activation: Activation = Activation.Inactive, actions: List<Action> = listOf(Action.Enable,Action.Remove),
                          catalog: Catalog? = null) =
        Row(id,Kind.CoreWasm,catalog,Installed(state,pkg),Activated(activation,pkg.packSha,pkg.manifestSha),actions)
    private fun ready(s: Snapshot = snapshot(listOf(available()))) = OptionalPluginPresentation(owner,session).also { assertTrue(it.observe(s)) }
    private fun receipt(q: Request, outcome: Outcome = Outcome.Applied) = Receipt(owner,session,q.requestId,outcome)
    @Test fun hiddenAndReadOnlyHaveNoAction() {
        val a=OptionalPluginPresentation(owner,session)
        assertNull(a.snapshot);assertNull(a.review(id,Action.Install))
        assertFalse(a.observe(snapshot(emptyList(),capability=Capability.Hidden)))
        assertFalse(a.observe(snapshot(listOf(available()))))
        val b=ready(snapshot(listOf(available().copy(actions=emptyList())),capability=Capability.ReadOnly))
        assertNull(b.review(id,Action.Install))
        assertEquals(State.Available,OptionalPluginPresentation.state(b.snapshot!!.rows.single()))
    }
    @Test fun invalidProjectionAndActiveRemoveFailClosed() {
        for(r in listOf(available().copy(id="../escape"),available(p.copy(version="01.0.0")),
            available(p.copy(packSha="x".repeat(64))),available(p.copy(bytes=134217729)),
            available(p.copy(permissions=listOf(Permission.RankHint,Permission.RankHint))),
            available().copy(kind=Kind.DataPack),installed(activation=Activation.Active,actions=listOf(Action.Remove)),
            installed().copy(activation=Activated(Activation.Active,p2.packSha,p2.manifestSha)))) {
            assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(r))))
        }
        assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(),available()))))
    }
    @Test fun MutableInputCannotAlterSnapshotOrPlan() {
        val permissions=mutableListOf(Permission.RankHint)
        val actions=mutableListOf(Action.Install)
        val rows=mutableListOf(available(p.copy(permissions=permissions)).copy(actions=actions))
        val x=ready(snapshot(rows))
        permissions.clear();actions.clear();rows.clear()
        val proposal=x.review(id,Action.Install)!!
        assertEquals(listOf(Permission.RankHint),proposal.permissions.added)
        assertNull(x.expect(proposal.copy(),"request"))
        val request=x.expect(proposal,"request")!!
        assertTrue(x.pending);assertEquals(State.Available,OptionalPluginPresentation.state(x.snapshot!!.rows.single()))
        assertEquals(Settlement.Confirmed,x.settle(request,receipt(request),snapshot(listOf(installed()),2)))
        assertEquals(State.InstalledInactive,OptionalPluginPresentation.state(x.snapshot!!.rows.single()))
    }
    @Test fun updateDisabledPreservesStateAndReviewDiff() {
        for(state in listOf(Installation.Disabled,Installation.Installed)) {
            val row=installed(state=Installation.Disabled,actions=listOf(Action.Update),catalog=Catalog(Offer.Update,p2))
            val x=ready(snapshot(listOf(row)))
            val proposal=x.review(id,Action.Update)!!
            assertEquals(Installation.Disabled,proposal.previousState)
            assertEquals(listOf(Permission.ReadReviewedStatus),proposal.permissions.added)
            val q=x.expect(proposal,"update")!!
            val result=x.settle(q,receipt(q),snapshot(listOf(installed(p2,state)),2))
            assertEquals(if(state==Installation.Disabled) Settlement.Confirmed else Settlement.Unknown,result)
        }
    }
    @Test fun RuntimeOnlyEnableRequiresFreshViewButNotFakeStoreWrite() {
        val x=ready(snapshot(listOf(installed())))
        val q=x.expect(x.review(id,Action.Enable)!!,"enable")!!
        val active=installed(activation=Activation.Active,actions=listOf(Action.Disable))
        assertEquals(Settlement.Confirmed,x.settle(q,receipt(q),snapshot(listOf(active),2,stamp=q.proposal.inventory)))
        val stop=x.expect(x.review(id,Action.Disable)!!,"disable")!!
        assertEquals(Settlement.Unknown,x.settle(stop,receipt(stop),snapshot(listOf(installed(state=Installation.Disabled)),3,
            stamp=stop.proposal.inventory)))
        assertNull(x.snapshot)
    }
    @Test fun InstallCannotConfirmWithoutDurableInventoryAndExactPackage() {
        for(result in listOf(snapshot(listOf(installed(p2)),2),snapshot(listOf(installed()),1),
            snapshot(listOf(installed()),2,stamp=Stamp(1,"1".padStart(64,'0'))))) {
            val x=ready();val q=x.expect(x.review(id,Action.Install)!!,"install")!!
            assertEquals(Settlement.Unknown,x.settle(q,receipt(q),result))
            assertNull(x.snapshot)
        }
    }
    @Test fun StaleReviewAndInventoryEquivocationAreRejected() {
        val x=ready()
        val review=x.review(id,Action.Install)!!
        assertTrue(x.observe(snapshot(listOf(available(p2)),2)))
        assertNull(x.expect(review,"stale"))
        assertFalse(x.observe(snapshot(listOf(available()),1)))
        assertFalse(x.observe(snapshot(listOf(available(p2)),3,stamp=Stamp(2,"a".repeat(64)))))
        assertNull(x.snapshot)
    }
    @Test fun RemoveOnlyMatchesInactiveAuthorizationTombstone() {
        val x=ready(snapshot(listOf(installed(state=Installation.Disabled))))
        val q=x.expect(x.review(id,Action.Remove)!!,"remove")!!
        assertEquals(Settlement.Confirmed,x.settle(q,receipt(q),snapshot(listOf(available()),2)))
        assertEquals(State.Available,OptionalPluginPresentation.state(x.snapshot!!.rows.single()))
    }
    @Test fun UnknownAndForeignReceiptsNoOptimisticSuccess() {
        val x=ready();val q=x.expect(x.review(id,Action.Install)!!,"install")!!
        assertEquals(Settlement.Ignored,x.settle(q.copy(),receipt(q),snapshot(listOf(installed()),2)))
        assertTrue(x.pending)
        assertEquals(Settlement.Unknown,x.settle(q,receipt(q).copy(session="foreign"),snapshot(listOf(installed()),2)))
        assertNull(x.snapshot)
    }
    @Test fun RequestRetainedSingleUseUntilSessionClosed() {
        val x=ready()
        repeat(256) {
            val q=x.expect(x.review(id,Action.Install)!!,"request_$it")!!
            assertEquals(Settlement.Failed,x.settle(q,receipt(q,Outcome.Failed),snapshot(listOf(available()))))
        }
        val plan=x.review(id,Action.Install)!!
        assertNull(x.expect(plan,"request_0"))
        assertNull(x.expect(plan,"new"))
        assertNull(x.snapshot)
    }

    @Test fun ExactManifestIdVersionAndSignerGrammar() {
        for(valid in listOf("a","a--b","a.b-1","a".repeat(64))) {
            assertTrue(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available().copy(id=valid)))))
        }
        for(bad in listOf("1abc","a.1abc","a-","A","a_b","a..b","a".repeat(65))) {
            assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available().copy(id=bad)))))
        }
        for(value in listOf("0.0.0","4294967295.4294967295.4294967295"))
            assertTrue(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(p.copy(version=value))))))
        for(value in listOf("4294967296.0.0","01.0.0","1.0.0+build","10000000000.0.0"))
            assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(p.copy(version=value))))))
        for(value in listOf("Upper","a.b","a".repeat(65)))
            assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(p.copy(signerId=value))))))
    }
    @Test fun IndependentManifestKindsCannotBeRelabeled() {
        val data = p2.copy(kind=Kind.DataPack,abi=Abi.DataV1,permissions=emptyList(),requiredPermissions=emptyList())
        val mixed=installed(actions=listOf(Action.Update),catalog=Catalog(Offer.Update,data))
        assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(mixed))))
        assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(data)))))
        assertTrue(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(data).copy(kind=Kind.DataPack)))))
        assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(data.copy(abi=Abi.Core1V1)).copy(kind=Kind.DataPack)))))
        assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(
            available(data.copy(permissions=listOf(Permission.RankHint))).copy(kind=Kind.DataPack)))))
    }
    @Test fun ResolvedCallbackWithoutTrustedRequestNotDispatch() {
        val x=ready()
        val plan=x.review(id,Action.Install)!!
        assertEquals(Dispatch.Unconfirmed,x.dispatchState(plan))
        val q=x.expect(plan,"authorized")!!
        assertEquals(Dispatch.Pending,x.dispatchState(plan))
        assertEquals(Dispatch.Unconfirmed,x.dispatchState(plan.copy()))
        assertEquals(Settlement.Confirmed,x.settle(q,receipt(q),snapshot(listOf(installed()),2)))
        assertEquals(Dispatch.Confirmed,x.dispatchState(plan))
    }
    @Test fun ContradictoryFailureReadbackRequiresReconciliation() {
        val x=ready();val plan=x.review(id,Action.Install)!!
        val q=x.expect(plan,"authorized")!!
        assertEquals(Settlement.Unknown,x.settle(q,receipt(q,Outcome.Failed),snapshot(listOf(installed()),2)))
        assertEquals(Dispatch.Unconfirmed,x.dispatchState(plan));assertNull(x.snapshot)
        val y=ready();val pp=y.review(id,Action.Install)!!
        val qq=y.expect(pp,"failure")!!
        assertEquals(Settlement.Failed,y.settle(qq,receipt(qq,Outcome.Failed),snapshot(listOf(available()))))
        assertEquals(Dispatch.Failed,y.dispatchState(pp))
    }

    @Test fun MetadataOnlyAuthorityDoesNotInventRuntimeEvidence() {
        val offered=available().copy(managementOnly=true)
        val installed=installed().copy(managementOnly=true,activation=null,actions=listOf(Action.Disable,Action.Remove))
        val x=ready(snapshot(listOf(offered)));val q=x.expect(x.review(id,Action.Install)!!,"install-meta")!!
        assertEquals(Settlement.Confirmed,x.settle(q,receipt(q),snapshot(listOf(installed),2)))
        assertEquals(State.InstalledMetadataOnly,OptionalPluginPresentation.state(x.snapshot!!.rows.single()))
        assertNull(x.review(id,Action.Enable))
        val q2=x.expect(x.review(id,Action.Disable)!!,"disable-meta")!!
        val disabled=installed.copy(installed=Installed(Installation.Disabled,p),actions=listOf(Action.Remove))
        assertEquals(Settlement.Confirmed,x.settle(q2,receipt(q2),snapshot(listOf(disabled),3)))
        assertEquals(State.Disabled,OptionalPluginPresentation.state(x.snapshot!!.rows.single()))
        assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(installed.copy(actions=listOf(Action.Enable))))))
    }

    @Test fun OptionalToRequiredChangeIsNotInvisiblePermissionUpdate() {
        val previous=p2.copy(version="1.0.0",packSha=p.packSha,manifestSha=p.manifestSha,
            requiredPermissions=listOf(Permission.RankHint),optionalPermissions=listOf(Permission.ReadReviewedStatus))
        val row=installed(previous,actions=listOf(Action.Update),catalog=Catalog(Offer.Update,p2))
        val x=ready(snapshot(listOf(row)));val plan=x.review(id,Action.Update)!!
        assertTrue(plan.permissions.added.isEmpty())
        assertEquals(listOf(Permission.ReadReviewedStatus),plan.permissions.newlyRequired)
        assertFalse(OptionalPluginPresentation(owner,session).observe(snapshot(listOf(available(p2.copy(requiredPermissions=listOf(Permission.RankHint)))))))
    }
}
