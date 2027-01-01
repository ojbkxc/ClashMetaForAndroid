package com.github.kr328.clash.service

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import com.github.kr328.clash.service.util.asDnsServerText

/** Android has no resolv.conf. Observe only the OS effective physical default,
 * never bypass an external VPN, bind sockets, or substitute public DNS. */
internal fun captureColdImportSystemDns(context: Context): List<String> {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return emptyList()
    return try {
        val manager = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
            ?: return emptyList()
        fun eligible(network: Network): Boolean {
            val caps = manager.getNetworkCapabilities(network) ?: return false
            if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) ||
                !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN) ||
                !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) ||
                !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED) ||
                caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_CAPTIVE_PORTAL) ||
                (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P &&
                    !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_SUSPENDED))) return false
            return caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) ||
                caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) ||
                caps.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH) ||
                (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && caps.hasTransport(NetworkCapabilities.TRANSPORT_USB)) ||
                (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM && caps.hasTransport(NetworkCapabilities.TRANSPORT_SATELLITE))
        }
        readStableColdDns({ manager.activeNetwork }, ::eligible) { network ->
            val links = manager.getLinkProperties(network)
            if (links == null || links.routes.none { it.isDefaultRoute }) null
            else links.dnsServers.filterNot { it.isAnyLocalAddress || it.isLoopbackAddress || it.isMulticastAddress }
                .map { it.asDnsServerText(true) }
        }
    } catch (_: RuntimeException) { emptyList() }
}
