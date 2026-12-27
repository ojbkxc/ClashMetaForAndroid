package com.github.kr328.clash.service.clash.module

import android.app.Service
import android.content.Intent
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import androidx.core.content.getSystemService
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.service.util.asSocketAddressText
import com.github.kr328.clash.service.util.sendBroadcastSelf
import kotlinx.coroutines.channels.Channel

class NetworkObserveModule(service: Service) : Module<Network?>(service, Channel.CONFLATED) {
    private val connectivity = service.getSystemService<ConnectivityManager>()!!
    private val updates = Channel<Unit>(Channel.CONFLATED)
    private val selection = NetworkSelection<Network>()
    private val request = NetworkRequest.Builder().apply {
        addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
        addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            addCapability(NetworkCapabilities.NET_CAPABILITY_FOREGROUND)
        }
        addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED)
    }.build()

    private fun priority(caps: NetworkCapabilities?): Int? = when {
        caps == null || caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) -> null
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
        properties?.dnsServers.orEmpty().map { it.asSocketAddressText(53) }.distinct()

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            // From API 26, Android guarantees ordered caps/link callbacks after available.
            // Do not synchronously query their changing state on those versions.
            val legacy = Build.VERSION.SDK_INT < Build.VERSION_CODES.O
            val caps = if (legacy) connectivity.getNetworkCapabilities(network) else null
            val links = if (legacy) connectivity.getLinkProperties(network) else null
            selection.available(network, priority(caps), validated(caps), dns(links))
            updates.trySend(Unit)
        }

        override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
            selection.capabilities(network, priority(caps), validated(caps))
            updates.trySend(Unit)
        }

        override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) {
            selection.dns(network, dns(properties))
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
            return // leave Android's default network intact
        }
        val publication = NetworkPublication<Network>()
        try {
            for (unused in updates) {
                val next = selection.best()
                val change = publication.accept(next)
                if (change.dnsChanged) Clash.notifyDnsChanged(next.dns)
                if (change.pathChanged) {
                    // This is the currently selected physical network (or none), never the
                    // callback's lost network. Invalidate old RTTs and reset stale connections
                    // also on loss/recovery. First publication during startup needs no reset.
                    if (change.resetConnections) {
                        Clash.notifyNetworkChanged()
                        service.sendBroadcastSelf(Intent(Intents.ACTION_PHYSICAL_NETWORK_CHANGED))
                    }
                    enqueueEvent(next.network)
                }
            }
        } finally {
            runCatching { connectivity.unregisterNetworkCallback(callback) }
            updates.close()
            Clash.notifyDnsChanged(emptyList())
        }
    }
}
