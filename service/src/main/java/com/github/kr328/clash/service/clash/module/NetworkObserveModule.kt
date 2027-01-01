package com.github.kr328.clash.service.clash.module

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.app.Service
import android.content.Intent
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import androidx.annotation.RequiresApi
import androidx.core.content.getSystemService
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.bridge.NodeProbeNetwork
import com.github.kr328.clash.service.util.asDnsServerText
import com.github.kr328.clash.service.util.sendBroadcastSelf
import kotlinx.coroutines.channels.Channel

class NetworkObserveModule(service: Service) : Module<Network?>(service, Channel.CONFLATED) {
    companion object {
        private val ownership = NetworkObserverOwnership()
    }
    private val connectivity = service.getSystemService<ConnectivityManager>()!!
    private val updates = Channel<Unit>(Channel.CONFLATED)
    private val selection = NetworkSelection<Network>()
    private val initialSystemDns = if (Clash.isRust) InitialSystemDnsGate<Network>(selection::isProbePath) else null

    internal suspend fun awaitInitialSystemDns() { initialSystemDns?.await() }
    @Volatile private var observing = false
    @Volatile private var probePath: Pair<Network, Long>? = null

    @RequiresApi(Build.VERSION_CODES.M)
    private fun canProbe(choice: NetworkSelection.Choice<Network>): Boolean {
        val network = choice.network ?: return false
        if (!observing || !selection.isProbePath(choice)) return false
        val caps = connectivity.getNetworkCapabilities(network) ?: return false
        // Reject unknown/virtual or restricted paths. Android internet
        // validation is a selection preference, not proof a socket is direct:
        // a usable physical link can fail the OS validation endpoint.
        return !caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) &&
            priority(caps)?.let { it < 20 } == true &&
            caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN) &&
            caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
            caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED)
    }

    @RequiresApi(Build.VERSION_CODES.M)
    private fun publishProbe(choice: NetworkSelection.Choice<Network>) {
        val network = choice.network
        val next = if (network != null && runCatching { canProbe(choice) }.getOrDefault(false))
            network to choice.probeEpoch else null
        if (next == probePath) return
        probePath = next
        Clash.setNodeProbeNetwork(this, next?.let {
            NodeProbeNetwork { fd ->
                runCatching {
                    if (probePath !== next || !canProbe(choice)) false
                    else if (fd == -1) true
                    else if (fd < 0) false
                    else {
                        // fromFd duplicates a borrowed Go descriptor; only the
                        // duplicate is closed, and both refer to the same socket.
                        ParcelFileDescriptor.fromFd(fd).use { duplicate ->
                            network!!.bindSocket(duplicate.fileDescriptor)
                        }
                        probePath === next && canProbe(choice)
                    }
                }.getOrDefault(false)
            }
        })
    }

    private val request = NetworkRequest.Builder().apply {
        addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
        addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            addCapability(NetworkCapabilities.NET_CAPABILITY_FOREGROUND)
        }
        addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED)
    }.build()

    private fun suspended(caps: NetworkCapabilities): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.P &&
            !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_SUSPENDED)

    private fun priority(caps: NetworkCapabilities?): Int? = when {
        caps == null || suspended(caps) || caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) ||
                !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN) ||
                !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) ||
                !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED) -> null
        caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> 0
        caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> 1
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && caps.hasTransport(NetworkCapabilities.TRANSPORT_USB) -> 2
        caps.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH) -> 3
        caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> 4
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM && caps.hasTransport(NetworkCapabilities.TRANSPORT_SATELLITE) -> 5
        else -> 20
    }

    private fun validated(caps: NetworkCapabilities?) = Build.VERSION.SDK_INT >= Build.VERSION_CODES.M &&
        caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true

    private fun dns(properties: LinkProperties?) =
        properties?.dnsServers.orEmpty().map { it.asDnsServerText(Clash.isRust) }.distinct()

    private fun linkPath(properties: LinkProperties?) = properties?.let {
        val defaults = it.routes.filter { route -> route.isDefaultRoute }
        val routes = defaults.mapTo(mutableSetOf()) { route -> "${route.destination}|${route.gateway?.hostAddress.orEmpty()}" }
        val source = soleIpv4Source(defaults.map { route -> route.destination.address },
            it.linkAddresses.asSequence().map { link -> link.address })
        val nat64Prefix = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) it.nat64Prefix?.toString() else null
        NetworkSelection.LinkPath(it.interfaceName, routes, nat64Prefix, source)
    }

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            // From API 26, Android guarantees ordered caps/link callbacks after available.
            // Do not synchronously query their changing state on those versions.
            val legacy = Build.VERSION.SDK_INT < Build.VERSION_CODES.O
            val caps = if (legacy) connectivity.getNetworkCapabilities(network) else null
            val links = if (legacy) connectivity.getLinkProperties(network) else null
            selection.available(network, priority(caps), validated(caps), dns(links),
                linksKnown = legacy && links != null, path = linkPath(links),
                validationKnown = Build.VERSION.SDK_INT >= Build.VERSION_CODES.M && caps != null,
                capabilitiesKnown = caps != null)
            updates.trySend(Unit)
        }

        override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
            val status = selection.capabilities(network, priority(caps), validated(caps),
                validationKnown = Build.VERSION.SDK_INT >= Build.VERSION_CODES.M)
            if (status != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.M)
                ownership.publish(this@NetworkObserveModule) {
                    if (observing) D.record(D.Source.NETWORK, D.Event.NETWORK_VALIDATION_CHANGED, detail = status)
                }
            updates.trySend(Unit)
        }

        override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) {
            selection.dns(network, dns(properties), linkPath(properties))
            updates.trySend(Unit)
        }

        override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
            // A blocked path must stop supporting new probes or supplying DNS before onLost.
            val status = selection.blocked(network, blocked)
            if (status != null)
                ownership.publish(this@NetworkObserveModule) {
                    if (observing) D.record(D.Source.NETWORK, D.Event.NETWORK_BLOCKED_CHANGED, detail = status)
                }
            updates.trySend(Unit)
        }

        override fun onLosing(network: Network, maxMsToLive: Int) {
            selection.losing(network)
            updates.trySend(Unit)
        }

        override fun onLost(network: Network) {
            selection.lost(network)
            updates.trySend(Unit)
        }
    }

    override suspend fun run() {
        try {
            connectivity.registerNetworkCallback(request, callback)
        } catch (e: RuntimeException) {
            Log.w("Network observation unavailable", e)
            D.record(D.Source.NETWORK, D.Event.NETWORK_OBSERVE_REGISTRATION, D.Level.WARNING, detail = 0)
            initialSystemDns?.unavailable()
            return // leave Android's default network intact
        }
        ownership.claim(this) {
            Clash.claimNodeProbeNetwork(this)
            Clash.claimSystemDnsObserver(this)
            observing = true
            D.record(D.Source.NETWORK, D.Event.NETWORK_OBSERVE_REGISTRATION, detail = 1)
        }
        // A registered observer with no callbacks still has an initial absent
        // selection to report. An empty publication never resets connections.
        updates.trySend(Unit)
        val diagnostics = SelectedPathDiagnosticPublication()
        val publication = NetworkPublication<Network>()
        val recovery = NetworkRecoveryDiagnostics()
        try {
            for (unused in updates) {
                var event: NetworkSelection.Choice<Network>? = null
                ownership.publish(this) {
                    // Acquire owner first, then take one coherent selection
                    // snapshot. Never cache DNS or path status while waiting
                    // behind a callback publication or retired owner.
                    val observation = selection.observation()
                    val next = observation.choice
                    val change = publication.accept(next)
                    val observedAt = if (change.pathChanged) SystemClock.elapsedRealtime() else 0L
                    change.notifyNative(
                        dns = { resetConnections ->
                            Clash.notifyDnsChanged(next.dns, resetConnections)
                            D.record(D.Source.NETWORK, D.Event.DNS_CHANGED, detail = next.dns.size.coerceAtMost(999))
                        },
                        path = { Clash.notifyNetworkChanged() },
                    )
                    initialSystemDns?.published(next)
                    if (change.resetConnections) {
                        service.sendBroadcastSelf(Intent(Intents.ACTION_PHYSICAL_NETWORK_CHANGED))
                    }
                    // A new probe callback must not run against previous-path DNS
                    // or race the reset which invalidates fresh measurements.
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) publishProbe(next)
                    // The OS may deliver capabilities and blocked callbacks before
                    // link properties make this candidate selectable. Record the
                    // first owned selected snapshot even if no transition fired.
                    val diagnostic = diagnostics.observe(observation.diagnostic)
                    diagnostic.presence?.let { D.record(D.Source.NETWORK, D.Event.NETWORK_PATH_OBSERVED, detail = it) }
                    diagnostic.validation?.let { D.record(D.Source.NETWORK, D.Event.NETWORK_PATH_VALIDATION_STATE, detail = it) }
                    diagnostic.blocked?.let { D.record(D.Source.NETWORK, D.Event.NETWORK_PATH_BLOCKED_STATE, detail = it) }
                    if (change.pathChanged) {
                        val hasPath = next.network != null
                        D.record(D.Source.NETWORK, D.Event.NETWORK_PATH_CHANGED, detail = if (hasPath) 1 else 0)
                        val recoveredAfter = recovery.observe(hasPath, observedAt)
                        if (hasPath) {
                            D.record(D.Source.NETWORK, D.Event.NETWORK_PATH_TYPE, detail = observation.diagnostic?.type ?: 0)
                            if (recoveredAfter != null)
                                D.record(D.Source.NETWORK, D.Event.NETWORK_PATH_RESTORED, detail = recoveredAfter)
                        } else {
                            D.record(D.Source.NETWORK, D.Event.NETWORK_PATH_LOST, D.Level.WARNING)
                        }
                        // The channel belongs only to this runtime; do not
                        // suspend while holding the observer ownership lock.
                        event = next
                    }
                }
                event?.let { enqueueEvent(it.network) }
            }
        } finally {
            initialSystemDns?.unavailable()
            observing = false
            probePath = null
            ownership.release(this) {
                Clash.releaseNodeProbeNetwork(this)
                if (Clash.isRust) Clash.releaseSystemDnsObserver(this) else Clash.notifyDnsChanged(emptyList())
            }
            runCatching { connectivity.unregisterNetworkCallback(callback) }
            updates.close()
        }
    }
}
