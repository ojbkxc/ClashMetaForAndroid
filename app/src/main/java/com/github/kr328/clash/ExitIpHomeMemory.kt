package com.github.kr328.clash

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Handler
import android.os.Looper
import com.github.kr328.clash.remote.Broadcasts
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.remote.StatusClient
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.util.UUID
import java.util.concurrent.atomic.AtomicLong

/** Only one foreground, in-memory observation. Network callbacks do not perform network I/O. */
internal object ExitIpHomeMemory {
    private val watchEpochs = AtomicLong()
    internal val attempts = HomeExitIpAttemptGate()

    class Watch(val manager: ConnectivityManager) {
        val attemptEpoch = watchEpochs.incrementAndGet()
        val generation = AtomicLong()
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = changed()
            override fun onLost(network: Network) = changed()
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) = changed()
        }
        val broadcasts = object : Broadcasts.Observer {
            override fun onServiceRecreated() = changed()
            override fun onStarted() = changed()
            override fun onStopped(cause: String?) = changed()
            override fun onProfileChanged() = changed()
            override fun onProfileLoaded() = changed()
            override fun onProfileUpdateCompleted(uuid: UUID?) = changed()
            override fun onProfileUpdateFailed(uuid: UUID?, reason: String?) = changed()
        }
        private fun changed() {
            val changedAt = generation.incrementAndGet()
            Handler(Looper.getMainLooper()).post {
                if (watch === this && observed?.generation?.let { it < changedAt } == true) clear()
            }
        }
    }

    private data class Observation(val scope: ExitIpHomeScope, val generation: Long, val value: ExitIpResult)
    private var watch: Watch? = null
    private var observed: Observation? = null

    // Main thread. Starting a new observation invalidates the previous one.
    fun currentOrBegin(context: Context): Watch? = watch ?: begin(context)

    fun begin(context: Context): Watch? {
        clear()
        if (Build.VERSION.SDK_INT < 30) return null
        val next = Watch(context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager)
        try { next.manager.registerDefaultNetworkCallback(next.callback) } catch (_: Exception) { return null }
        Remote.broadcasts.addObserver(next.broadcasts)
        watch = next
        return next
    }

    fun clear(expected: Watch? = null) {
        val current = watch ?: return
        if (expected != null && current !== expected) return
        current.generation.incrementAndGet()
        attempts.retireReservations()
        observed = null
        watch = null
        Remote.broadcasts.removeObserver(current.broadcasts)
        runCatching { current.manager.unregisterNetworkCallback(current.callback) }
    }

    fun publish(owner: Watch, scope: ExitIpHomeScope, generation: Long, value: ExitIpResult): Boolean {
        if (watch !== owner || owner.generation.get() != generation || !scope.matches(scope)) return false
        observed = Observation(scope, generation, value)
        return true
    }

    fun hasConfirmedObservation(): Boolean = observed?.generation?.let { it == watch?.generation?.get() } == true

    suspend fun displayFor(context: Context, engine: String, profile: String, mode: String, node: String?): String? {
        val current = observed ?: return null
        val owner = watch ?: return null
        if (current.generation != owner.generation.get()) { clear(owner); return null }
        val scope = withContext(Dispatchers.IO) {
            val manager = owner.manager
            val net = manager.activeNetwork ?: return@withContext null
            val status = StatusClient(context).currentStatus()?.takeIf { it.tun == true }
            val generation = status?.generation ?: return@withContext null
            ExitIpHomeScope(engine, profile, mode, node, generation, net.networkHandle)
        }
        if (watch !== owner || observed !== current) return null
        if (current.generation != owner.generation.get() || scope == null || !current.scope.matches(scope)) {
            clear(owner)
            return null
        }
        return current.value.address
    }
}
