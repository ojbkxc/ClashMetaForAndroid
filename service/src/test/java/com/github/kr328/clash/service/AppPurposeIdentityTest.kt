package com.github.kr328.clash.service

import com.github.kr328.clash.service.route.*
import org.junit.Assert.*
import org.junit.Test

class AppPurposeIdentityTest {
    private val packageName = "com.fixture.app"
    private val valid = AppIdentityRecord(packageName,10010,null,false,true,true,
        listOf(byteArrayOf(1,2,3)))

    private fun source(record: AppIdentityRecord? = valid,
                       owners: List<String>? = listOf(packageName),
                       eligible: Boolean = true, throws: Boolean = false) = object : AppIdentitySource {
        override fun eligibleUid(uid: Int) = eligible
        override fun exactPackage(name: String): AppIdentityRecord? {
            if (throws) throw SecurityException("fixture")
            return record
        }
        override fun packagesForUid(uid: Int) = owners
    }

    @Test fun currentSignersAreAnExactSetAndRotationChangesDigest() {
        val a = byteArrayOf(1,2,3)
        val b = byteArrayOf(4,5,6)
        val s = AppIdentityVerifier.signerDigest(listOf(a,b))
        assertNotNull(s); assertEquals(64,s!!.length)
        assertEquals(s,AppIdentityVerifier.signerDigest(listOf(b,a)))
        assertNotEquals(s,AppIdentityVerifier.signerDigest(listOf(a)))
        assertNull(AppIdentityVerifier.signerDigest(listOf(a,a)))
        assertNull(AppIdentityVerifier.signerDigest(emptyList()))
    }

    @Test fun exactUniqueNormalAppAndCurrentSignature() {
        val good = AppIdentityVerifier.resolve(source(), packageName)!!
        assertEquals(packageName, good.packageName)
        assertEquals(10010,good.uid)
        assertNotEquals(good, AppIdentityVerifier.resolve(source(valid.copy(signingCertificates=listOf(byteArrayOf(9)))),packageName))
        for (bad in listOf(
            valid.copy(packageName="com.fixture.other"), valid.copy(sharedUserId="shared"),
            valid.copy(system=true), valid.copy(installed=false), valid.copy(enabled=false),
            valid.copy(signingCertificates=null)
        )) assertNull(AppIdentityVerifier.resolve(source(bad),packageName))
        assertNull(AppIdentityVerifier.resolve(source(owners=listOf(packageName,"com.fixture.second")),packageName))
        assertNull(AppIdentityVerifier.resolve(source(owners=null),packageName))
        assertNull(AppIdentityVerifier.resolve(source(owners=listOf("com.fixture.other")),packageName))
        assertNull(AppIdentityVerifier.resolve(source(eligible=false),packageName))
        assertNull(AppIdentityVerifier.resolve(source(throws=true),packageName))
        assertNull(AppIdentityVerifier.resolve(source(),"${packageName}."))
    }

    @Test fun applicationEditCapabilityRequiresLiveIdentityObserverOwner() {
        val fence = AppPurposeFence()
        val owner = Any()
        assertFalse(fence.hasLiveOwner())
        fence.beginInstall()
        assertFalse(fence.hasLiveOwner())
        fence.bind(owner)
        assertTrue(fence.hasLiveOwner())
        fence.invalidate()
        assertTrue(fence.hasLiveOwner()) // a bound observer can accept a first or replacement policy
        fence.unbind(Any())
        assertTrue(fence.hasLiveOwner())
        fence.unbind(owner)
        assertFalse(fence.hasLiveOwner())
    }

    @Test fun boundPolicyRejectsOtherOwnerProfileRevisionAndDuplicateIdentities() {
        val owner = Any()
        val fence = AppPurposeFence()
        val a = AppIdentityVerifier.resolve(source(),packageName)!!
        val b = a.copy(packageName="com.fixture.other",uid=10011)
        assertTrue(fence.publish(fence.beginInstall(),"p","1",listOf(a)).isEmpty())
        fence.bind(owner)
        assertEquals(setOf(a.packageName),fence.publish(fence.beginInstall(),"p","1",
            listOf(a,b,b.copy(packageName="com.fixture.third"))))
        assertNull(fence.snapshot(Any(),"p","1"))
        assertNull(fence.snapshot(owner,"q","1"))
        assertNull(fence.snapshot(owner,"p","2"))
        assertEquals(a,fence.snapshot(owner,"p","1")!!.policy!!.byUid[10010])
    }

    @Test fun packageRemovalUidReuseAndOwnerReplacementRevokeWithoutResurrection() {
        val fence=AppPurposeFence()
        val owner=Any()
        val replacement=Any()
        val a=AppIdentityVerifier.resolve(source(),packageName)!!
        val b=a.copy(packageName="com.fixture.other",uid=10011)
        fence.bind(owner)
        fence.publish(fence.beginInstall(),"p","1",listOf(a,b))
        val before=fence.snapshot(owner,"p","1")!!
        fence.invalidatePackage(owner,"com.other.package",10010)
        assertFalse(fence.isCurrent(before))
        assertFalse(fence.isPublished("p","1",a))
        assertTrue(fence.isPublished("p","1",b))
        fence.revokeIfCurrent(before,b.uid)
        assertTrue(fence.isPublished("p","1",b))
        val stage=fence.beginInstall()
        fence.invalidatePackage(owner,b.packageName,b.uid)
        assertTrue(fence.publish(stage,"p","2",listOf(b)).isEmpty())
        fence.bind(replacement)
        fence.unbind(owner)
        fence.publish(fence.beginInstall(),"p","3",listOf(b))
        assertTrue(fence.isPublished("p","3",b))
        fence.unbind(replacement)
        assertFalse(fence.isPublished("p","3",b))
    }
}
