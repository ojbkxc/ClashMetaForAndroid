package com.github.kr328.clash
import org.junit.Assert.*
import org.junit.Test
import com.github.kr328.clash.PluginHostAdmission as A

class PluginHostAdmissionTest {
    private val t=A.Trust("fixture.host","fixture.host.Service","a".repeat(64),3,5,"fixture.bind")
    private val o=A.Observed(t.packageName,t.serviceClass,10888,4,100,listOf(t.sha256),setOf(t.packageName),null,true,true,t.bindPermission,true,true,false)
    private fun admit(value:A.Observed)=A.inspect(t,35,10777){value}
    @Test fun noDefaultTrustNeverReadsOrBinds() {
        assertNull(A.productionTrust)
        assertEquals(A.Result.Blocked(A.Unavailable.NoTrust),A.inspect(A.productionTrust,35,10777){ error("must not read") })
        assertEquals(A.Result.Blocked(A.Unavailable.UnsupportedPlatform),A.inspect(t,27,10777){error("must not read")})
        assertEquals(A.Result.Blocked(A.Unavailable.Unverified),A.inspect(t.copy(sha256="bad"),35,10777){error("must not read")})
    }
    @Test fun exactIdentityIsOnlyAdmissionAndReplacementRetiresIt() {
        val r=admit(o) as A.Result.IdentityAccepted
        assertEquals(A.Identity(t.packageName,t.serviceClass,10888,4,100,t.sha256),r.identity)
        assertTrue(A.stillSame(r.identity,admit(o)))
        assertFalse(A.stillSame(r.identity,admit(o.copy(lastUpdateTime=101))))
        assertFalse(A.stillSame(r.identity,admit(o.copy(versionCode=5))))
        assertFalse(A.stillSame(r.identity,admit(o.copy(uid=10889))))
    }
    @Test fun wrongOrAmbiguousIdentityUnavailable() {
        listOf(o.copy(packageName="other.host"),o.copy(serviceClass="other.Service"),
            o.copy(uid=10777),o.copy(uid=0),o.copy(currentSigners=emptyList()),
            o.copy(currentSigners=listOf("b".repeat(64))),o.copy(currentSigners=listOf(t.sha256,"b".repeat(64))),
            o.copy(packagesForUid=setOf(t.packageName,"other.host")),o.copy(packagesForUid=emptySet()),
            o.copy(sharedUserId="shared"),o.copy(enabled=false),o.copy(exported=false),o.copy(bindPermission=null),
            o.copy(lastUpdateTime=0),o.copy(versionCode=2),o.copy(versionCode=6),o.copy(applicationUid=false),o.copy(sameUser=false),o.copy(systemApp=true)).forEach {
            assertEquals(A.Result.Blocked(A.Unavailable.Unverified),admit(it))
        }
        assertEquals(A.Result.Blocked(A.Unavailable.MissingOrInvisible),A.inspect(t,35,10777){null})
        assertEquals(A.Result.Blocked(A.Unavailable.Unverified),A.inspect(t,35,10777){throw SecurityException("fixture")})
    }
}
