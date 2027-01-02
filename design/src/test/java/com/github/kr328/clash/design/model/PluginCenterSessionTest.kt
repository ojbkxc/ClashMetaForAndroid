package com.github.kr328.clash.design.model

import com.github.kr328.clash.design.model.OptionalPluginPresentation.*
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class PluginCenterSessionTest {
    private val owner = "owner"
    private val session = "session"
    private val id = "blueplanet.rank"
    private val pack = PackageRef(Kind.CoreWasm, Abi.Core1V1, "1.0.0", "a".repeat(64), "b".repeat(64), "test", listOf(Permission.RankHint), 512)
    private fun snapshot(revision: Long, row: Row) = Snapshot(owner, session, revision, Stamp(revision,revision.toString().padStart(64,'0')), Capability.Manage, listOf(row))
    private val available = Row(id,Kind.CoreWasm,Catalog(Offer.Install,pack),null,null,listOf(Action.Install))
    private val inactive = Row(id,Kind.CoreWasm,null,Installed(Installation.Installed,pack),Activated(Activation.Inactive,pack.packSha,pack.manifestSha),listOf(Action.Enable,Action.Remove))
    private inner class Fixture : PluginCenterSession.Host {
        override val owner = this@PluginCenterSessionTest.owner
        override val session = this@PluginCenterSessionTest.session
        var authorizeCount = 0; var applyCount = 0; var closed = false; var approve = true; var invalid = false
        var beforeAuthorization: suspend () -> Unit = {}
        override suspend fun readback() = snapshot(1,available)
        override suspend fun authorize(proposal: Proposal): String? { authorizeCount++; beforeAuthorization(); return if (approve) "request" else null }
        override suspend fun apply(request: Request): PluginCenterSession.Result {
            applyCount++
            return PluginCenterSession.Result(Receipt(owner,session,request.requestId,Outcome.Applied),snapshot(2,if(invalid) available else inactive))
        }
        override fun close() { closed = true }
    }
    @Test fun noHostDoesNotCreateInventoryOrActions() = runBlocking {
        val x=PluginCenterSession(null);assertFalse(x.refresh());assertNull(x.snapshot);assertNull(x.review(id,Action.Install));x.close()
    }
    @Test fun exactReviewAndIndependentApprovalRequired() = runBlocking {
        val h=Fixture();val x=PluginCenterSession(h);assertTrue(x.refresh());val proposal=x.review(id,Action.Install)!!
        assertEquals(Settlement.Ignored,x.confirm(proposal.copy()));assertEquals(0,h.authorizeCount)
        h.approve=false;assertEquals(Settlement.Ignored,x.confirm(proposal));assertEquals(0,h.applyCount)
        h.approve=true;val next=x.review(id,Action.Install)!!;assertEquals(Settlement.Confirmed,x.confirm(next));assertEquals(1,h.applyCount)
        assertEquals(State.InstalledInactive,OptionalPluginPresentation.state(x.snapshot!!.rows.single()))
        assertEquals(Settlement.Ignored,x.confirm(next));assertEquals(1,h.applyCount)
    }
    @Test fun closeDuringAuthorizationCannotApplyAndInvalidReadbackRetires() = runBlocking {
        val h=Fixture();val x=PluginCenterSession(h);x.refresh();val q=x.review(id,Action.Install)!!
        h.beforeAuthorization={ x.close() };assertEquals(Settlement.Ignored,x.confirm(q));assertEquals(0,h.applyCount);assertTrue(h.closed)
        val h2=Fixture();val y=PluginCenterSession(h2);y.refresh();h2.invalid=true
        assertEquals(Settlement.Unknown,y.confirm(y.review(id,Action.Install)!!));assertNull(y.snapshot);assertTrue(h2.closed)
    }
}
