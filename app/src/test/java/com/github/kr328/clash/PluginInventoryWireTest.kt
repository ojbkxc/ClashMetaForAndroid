package com.github.kr328.clash
import org.junit.Assert.*
import org.junit.Test

class PluginInventoryWireTest {
    private val n=ByteArray(32){1};private val s=ByteArray(32){2};private val q=ByteArray(32){3}
    private val ident=PluginHostAdmission.Identity("fixture.host","fixture.host.Service",10888,4,100,"a".repeat(64))
    private val observed=PluginHostAdmission.Result.IdentityAccepted(ident)
    private val g=PluginInventoryWire.acceptGrant(PluginInventoryWire.grant(n,s,100)!!,n)!!
    private fun lease()=PluginInventoryLease.open(ident,observed,g,1000,1001)!!
    @Test fun grantExactWireAndOnlyReadCapability(){
        val raw=PluginInventoryWire.grant(n,s,100)!!;assertEquals(80,raw.size)
        assertArrayEquals(s,PluginInventoryWire.sessionBytes(g.sessionHex));assertEquals(100,g.ttlMs)
        assertNull(PluginInventoryWire.acceptGrant(raw,q));assertNull(PluginInventoryWire.acceptGrant(raw+0.toByte(),n));assertNull(PluginInventoryWire.acceptGrant(raw.copyOf(79),n))
        assertNull(PluginInventoryWire.acceptGrant(raw.copyOf().apply{this[7]=2.toByte()},n))
        assertNull(PluginInventoryWire.acceptGrant(raw.copyOf().apply{this[11]=3.toByte()},n))
        assertNull(PluginInventoryWire.grant(n,s,0));assertNull(PluginInventoryWire.grant(n,n,100));assertNull(PluginInventoryWire.grant(ByteArray(32),s,100));assertNull(PluginInventoryWire.grant(n,s,30001))
    }
    @Test fun readbackDoesNotAcceptCrossSessionNonceOverflowOrTrailingBytes(){
        val payload=byteArrayOf(7,8);val raw=PluginInventoryWire.readback(s,q,payload)!!
        assertEquals(78,raw.size);assertArrayEquals(payload,PluginInventoryWire.acceptReadback(raw,s,q))
        assertNull(PluginInventoryWire.acceptReadback(raw,n,q));assertNull(PluginInventoryWire.acceptReadback(raw,s,n))
        assertNull(PluginInventoryWire.acceptReadback(raw+0.toByte(),s,q));assertNull(PluginInventoryWire.acceptReadback(raw.copyOf(77),s,q))
        assertNull(PluginInventoryWire.readback(s,q,ByteArray(65537)));assertNull(PluginInventoryWire.readback(s,q,ByteArray(0)))
        assertEquals(65536,PluginInventoryWire.acceptReadback(PluginInventoryWire.readback(s,q,ByteArray(65536))!!,s,q)!!.size)
    }
    @Test fun onlyOneReadReplayAndLateResponseRetire(){
        val x=lease();assertArrayEquals(s,x.begin(q,1002,observed));assertNull(x.begin(n,1003,observed))
        val raw=PluginInventoryWire.readback(s,q,byteArrayOf(9))!!;assertArrayEquals(byteArrayOf(9),x.complete(raw,q,1004,observed));assertNull(x.begin(q,1005,observed));assertNull(x.begin(n,1006,observed))
        val y=lease();assertNotNull(y.begin(q,1002,observed));y.close();assertNull(y.complete(raw,q,1003,observed))
    }
    @Test fun expirationAndChangedIdentityFailClosed(){
        assertNull(PluginInventoryLease.open(ident,observed,g,1000,1100));assertNull(lease().begin(q,1100,observed));assertNull(lease().begin(q,1000,observed))
        val changed=PluginHostAdmission.Result.IdentityAccepted(ident.copy(lastUpdateTime=101));assertNull(lease().begin(q,1002,changed))
        val x=lease();assertNotNull(x.begin(q,1002,observed));val raw=PluginInventoryWire.readback(s,q,byteArrayOf(9))!!;assertNull(x.complete(raw,q,1003,changed));assertNull(x.begin(n,1004,observed))
    }
}
