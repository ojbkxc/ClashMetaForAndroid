package com.github.kr328.clash

/** Client lifetime candidate. A verified envelope is not parsed inventory or authorization. */
internal class PluginInventoryLease private constructor(
    private val identity:PluginHostAdmission.Identity,
    private val session:ByteArray,private val issuedAt:Long,private val expiresAt:Long
) {
    private var retired=false
    private var lastTime=issuedAt
    private var inFlight:ByteArray?=null
    private val used=HashSet<String>()
    private fun hex(b:ByteArray)=b.joinToString(""){(it.toInt() and 255).toString(16).padStart(2,'0')}
    private fun valid(now:Long,observed:PluginHostAdmission.Result):Boolean {
        if(retired||now<lastTime||now>=expiresAt||!PluginHostAdmission.stillSame(identity,observed)) {close();return false}
        lastTime=now;return true
    }
    @Synchronized fun begin(nonce:ByteArray,now:Long,observed:PluginHostAdmission.Result):ByteArray? {
        if(!valid(now,observed))return null
        if(inFlight!=null)return null
        if(nonce.size!=32||nonce.all{it==0.toByte()}||nonce.contentEquals(session)||used.size>=32||!used.add(hex(nonce))){close();return null}
        inFlight=nonce.copyOf();return session.copyOf()
    }
    @Synchronized fun complete(raw:ByteArray,nonce:ByteArray,now:Long,observed:PluginHostAdmission.Result):ByteArray? {
        if(!valid(now,observed))return null
        val expected=inFlight
        if(expected==null||!expected.contentEquals(nonce)){close();return null}
        inFlight=null
        return PluginInventoryWire.acceptReadback(raw,session,expected).also{if(it==null)close()}
    }
    @Synchronized fun close(){retired=true;inFlight=null;used.clear()}
    companion object {
        /** Called only after a peer-verified wire handshake. Monotonic elapsed time. */
        fun open(expected:PluginHostAdmission.Identity,observed:PluginHostAdmission.Result,
                 handshake:PluginInventoryWire.Grant,requestStarted:Long,now:Long):PluginInventoryLease? {
            val ttl=handshake.ttlMs.toLong()
            if(!PluginHostAdmission.stillSame(expected,observed)||requestStarted<0||now<requestStarted||
                ttl !in 1..PluginInventoryWire.MAX_TTL_MS.toLong()||requestStarted>Long.MAX_VALUE-ttl||now>=requestStarted+ttl)return null
            val s=PluginInventoryWire.sessionBytes(handshake.sessionHex)?:return null
            return PluginInventoryLease(expected,s,now,requestStarted+ttl)
        }
    }
}
