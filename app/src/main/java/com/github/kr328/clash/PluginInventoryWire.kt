package com.github.kr328.clash
import java.nio.ByteBuffer
import java.security.MessageDigest

/** Byte contract only, never authenticates a peer or grants execution. */
internal object PluginInventoryWire {
    const val VERSION=1
    const val NONCE_BYTES=32
    const val MAX_PAYLOAD=65536
    const val MAX_TTL_MS=30000
    private const val OPEN_MAGIC=0x42504731 // BPG1
    private const val READ_MAGIC=0x42505231 // BPR1
    private const val READ_ONLY=1
    private const val GRANT_BYTES=80
    private const val READ_HEADER=76
    data class Grant(val sessionHex:String,val ttlMs:Int)
    private fun token(b:ByteArray)=b.size==NONCE_BYTES && b.any{it!=0.toByte()}
    private fun same(a:ByteArray,b:ByteArray)=MessageDigest.isEqual(a,b)
    private fun getToken(buf:ByteBuffer)=ByteArray(NONCE_BYTES).also{buf.get(it)}
    private fun hex(b:ByteArray)=b.joinToString(""){(it.toInt() and 255).toString(16).padStart(2,'0')}
    fun sessionBytes(s:String):ByteArray? {
        if(s.length!=64 || !s.all{it in '0'..'9' || it in 'a'..'f'}) return null
        return ByteArray(32){s.substring(it*2,it*2+2).toInt(16).toByte()}.takeIf(::token)
    }
    fun grant(nonce:ByteArray,session:ByteArray,ttl:Int):ByteArray? {
        if(!token(nonce)||!token(session)||same(nonce,session)||ttl !in 1..MAX_TTL_MS) return null
        return ByteBuffer.allocate(GRANT_BYTES).putInt(OPEN_MAGIC).putInt(VERSION).putInt(READ_ONLY)
            .put(nonce).put(session).putInt(ttl).array()
    }
    fun acceptGrant(raw:ByteArray,nonce:ByteArray):Grant? {
        if(raw.size!=GRANT_BYTES||!token(nonce)) return null
        val b=ByteBuffer.wrap(raw)
        if(b.int!=OPEN_MAGIC||b.int!=VERSION||b.int!=READ_ONLY) return null
        val echo=getToken(b);val session=getToken(b);val ttl=b.int
        if(!same(echo,nonce)||!token(session)||same(session,nonce)||ttl !in 1..MAX_TTL_MS) return null
        return Grant(hex(session),ttl)
    }
    fun readback(session:ByteArray,nonce:ByteArray,payload:ByteArray):ByteArray? {
        if(!token(session)||!token(nonce)||same(session,nonce)||payload.size !in 1..MAX_PAYLOAD) return null
        return ByteBuffer.allocate(READ_HEADER+payload.size).putInt(READ_MAGIC).putInt(VERSION)
            .put(session).put(nonce).putInt(payload.size).put(payload).array()
    }
    fun acceptReadback(raw:ByteArray,session:ByteArray,nonce:ByteArray):ByteArray? {
        if(raw.size !in (READ_HEADER+1)..(READ_HEADER+MAX_PAYLOAD) || !token(session)||!token(nonce)||same(session,nonce)) return null
        val b=ByteBuffer.wrap(raw)
        if(b.int!=READ_MAGIC||b.int!=VERSION||!same(getToken(b),session)||!same(getToken(b),nonce)) return null
        val len=b.int
        if(len!=b.remaining()||len !in 1..MAX_PAYLOAD) return null
        return ByteArray(len).also{b.get(it)}
    }
}
