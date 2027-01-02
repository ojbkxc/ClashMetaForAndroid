package com.lxseek.blueplanet.pluginipc

import android.os.IBinder
import android.os.Handler
import android.os.Looper
import android.os.RemoteException
import android.os.SystemClock
import com.github.kr328.clash.PluginInventoryWire
import com.github.kr328.clash.design.model.PluginInventoryPayload
import java.security.SecureRandom
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Optional read-only endpoint, never instantiated in the base APK.
 * Trusted source must already hold an immutable verified store projection
 * and independent receipt. No disk/network/worker or wait inside source.
 * No production source is registered here.
 */
internal class InventoryEndpoint(
    private val admission: InventoryAdmission,
    private val owner: String,
    private val source: (sessionHex: String) -> Sample?
) : IPluginInventoryV1.Stub(), AutoCloseable {
    data class Sample(val bytes: ByteArray, val receipt: PluginInventoryPayload.ExpectedReceipt)
    private val lock = ReentrantLock()
    private val timer = Handler(Looper.getMainLooper())
    private val rng = SecureRandom()
    private var lease: Lease? = null
    private var closed = false
    private data class Lease(
        val caller: InventoryAdmission.Identity, val session: ByteArray, val clientNonce: ByteArray,
        val ends: Long, val client: IBinder, val death: IBinder.DeathRecipient,
        val expiry: Runnable, val used: MutableSet<String> = HashSet()
    )
    private fun token(b: ByteArray?) = b != null && b.size == 32 && b.any { it != 0.toByte() }
    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it.toInt() and 255) }
    private fun fresh(l: Lease) = SystemClock.elapsedRealtime() < l.ends &&
        l.client.isBinderAlive && admission.current() == l.caller
    private fun retire(l: Lease) {
        if (lease !== l) return
        lease = null
        timer.removeCallbacks(l.expiry)
        try { l.client.unlinkToDeath(l.death, 0) } catch (_: NoSuchElementException) {}
    }
    private inline fun <T> transaction(orElse: T, block: () -> T): T {
        if (!lock.tryLock()) return orElse
        return try { if (closed) orElse else block() } finally { lock.unlock() }
    }
    override fun openInventory(protocolVersion: Int, clientNonce: ByteArray?, clientLiveness: IBinder?): ByteArray =
        transaction(byteArrayOf()) {
            val caller = admission.current() ?: return@transaction byteArrayOf()
            if (protocolVersion != 1 || !token(clientNonce) || clientLiveness == null ||
                !clientLiveness.isBinderAlive) return@transaction byteArrayOf()
            lease?.let {
                if (SystemClock.elapsedRealtime() >= it.ends || !it.client.isBinderAlive) retire(it)
                else return@transaction byteArrayOf()
            }
            val nonce = clientNonce!!.copyOf()
            val session = ByteArray(32).also(rng::nextBytes)
            val grant = PluginInventoryWire.grant(nonce, session, PluginInventoryWire.MAX_TTL_MS)
                ?: return@transaction byteArrayOf()
            lateinit var created: Lease
            val death = IBinder.DeathRecipient { lock.withLock { retire(created) } }
            val expiry = Runnable { lock.withLock { retire(created) } }
            created = Lease(caller, session, nonce, SystemClock.elapsedRealtime() + PluginInventoryWire.MAX_TTL_MS,
                clientLiveness, death, expiry)
            try { clientLiveness.linkToDeath(death, 0) }
            catch (_: RemoteException) { return@transaction byteArrayOf() }
            lease = created
            if (!fresh(created) || !timer.postDelayed(expiry, PluginInventoryWire.MAX_TTL_MS.toLong())) {
                retire(created); return@transaction byteArrayOf()
            }
            grant
        }
    override fun readInventory(sessionId: ByteArray?, requestNonce: ByteArray?): ByteArray =
        transaction(byteArrayOf()) {
            val l = lease ?: return@transaction byteArrayOf()
            if (admission.current() != l.caller || !token(sessionId) || !l.session.contentEquals(sessionId!!))
                return@transaction byteArrayOf()
            if (!fresh(l) || !token(requestNonce) || l.session.contentEquals(requestNonce!!) ||
                l.clientNonce.contentEquals(requestNonce) || l.used.size >= 32 || !l.used.add(hex(requestNonce))) {
                retire(l); return@transaction byteArrayOf()
            }
            val scope = hex(l.session)
            val sample = try { source(scope) } catch (_: RuntimeException) { null }
            val bytes = sample?.bytes?.takeIf { it.size in 1..PluginInventoryWire.MAX_PAYLOAD }?.copyOf()
            if (bytes == null || sample.receipt.session != scope || sample.receipt.owner != owner ||
                PluginInventoryPayload.decode(bytes, sample.receipt) == null || !fresh(l)) {
                retire(l); return@transaction byteArrayOf()
            }
            PluginInventoryWire.readback(l.session, requestNonce, bytes) ?: byteArrayOf()
        }
    override fun closeInventory(sessionId: ByteArray?) {
        // A close is cheap and must not be dropped on a contention race.
        lock.withLock {
            val l = lease ?: return
            if (admission.current() == l.caller && token(sessionId) && l.session.contentEquals(sessionId!!)) retire(l)
        }
    }
    override fun close() = lock.withLock { closed = true; lease?.let(::retire); Unit }
}
