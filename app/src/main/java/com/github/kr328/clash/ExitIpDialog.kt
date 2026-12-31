package com.github.kr328.clash

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Process
import com.github.kr328.clash.remote.StatusClient
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.service.model.HomeRouteReadback
import com.github.kr328.clash.util.withClash
import com.github.kr328.clash.util.withProfile
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.ConnectionPool
import okhttp3.Dns
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.IOException
import java.net.Proxy
import java.util.concurrent.TimeUnit

/** A bounded foreground observation; no saved IP, background refresh or direct fallback. */
internal object ExitIpDialog {
    private const val endpoint = "https://api.ip.sb/geoip"
    private const val maxBytes = 16384L

    private fun currentVpn(context: Context, manager: ConnectivityManager): Network? {
        // The owner identity cannot be reliably verified across old Android releases.
        if (Build.VERSION.SDK_INT < 30) return null
        val network = manager.activeNetwork ?: return null
        val caps = manager.getNetworkCapabilities(network) ?: return null
        return network.takeIf {
            caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) &&
                caps.ownerUid == Process.myUid() &&
                StatusClient(context).currentStatus()?.tun == true
        }
    }

    private data class RouteScope(val engine: String, val profile: String, val mode: String, val node: String?)

    private suspend fun routeScope(context: Context): RouteScope? = withTimeoutOrNull(2000L) {
        val profile = withProfile { queryActive()?.uuid }?.toString() ?: return@withTimeoutOrNull null
        val ui = UiStore(context)
        val route = withClash { queryHomeRoute(profile, ui.proxyExcludeNotSelectable, ui.proxyLastGroup) }
        if (route.status != HomeRouteReadback.Status.Confirmed || route.profileId != profile)
            return@withTimeoutOrNull null
        RouteScope(BuildConfig.CORE_ENGINE, profile, route.mode?.name ?: return@withTimeoutOrNull null,
            route.node?.name)
    }

    private data class PathScope(val network: Network, val scope: ExitIpHomeScope, val generation: Long)
    private data class Observed(val value: ExitIpResult, val scope: ExitIpHomeScope, val generation: Long)
    private suspend fun lookup(context: Context, watch: ExitIpHomeMemory.Watch,
                               attempt: HomeIpAttempt, ticket: HomeExitIpAttemptGate.Preflight): Observed? = withContext(Dispatchers.IO) {
        val expected = attempt.key
        val expectedGeneration = attempt.generation
        val manager = watch.manager
        val generation = watch.generation
        kotlinx.coroutines.delay(200)
        var observedScope: PathScope? = null
        val value = observeExitIp(snapshot = snapshot@{
            val before = generation.get()
            val network = currentVpn(context, manager) ?: return@snapshot null
            val route = routeScope(context) ?: return@snapshot null
            val session = StatusClient(context).currentStatus()?.takeIf { it.tun == true }?.generation
                ?: return@snapshot null
            if (before == generation.get() && currentVpn(context, manager) == network)
                PathScope(network, ExitIpHomeScope(route.engine, route.profile, route.mode, route.node,
                    session, network.networkHandle), before).takeIf { it.scope == expected &&
                        it.generation == expectedGeneration } else null
        }, fetch = { scope ->
            observedScope = scope
            currentCoroutineContext().ensureActive()
            if (watch.attemptEpoch == attempt.watchEpoch && generation.get() == scope.generation &&
                scope.scope == attempt.key && scope.generation == attempt.generation &&
                ExitIpHomeMemory.attempts.commit(ticket, attempt, android.os.SystemClock.elapsedRealtime())) {
                currentCoroutineContext().ensureActive()
                if (generation.get() == scope.generation) fetch(scope.network) else null
            } else null
        })
        val confirmed = observedScope
        if (confirmed != null && value != null && confirmed.generation == generation.get())
            Observed(value, confirmed.scope, confirmed.generation) else null
    }

    private suspend fun fetch(network: Network): ExitIpResult? {
        // Bind both DNS and sockets to the verified network. No default-network fallback
        // on VPN loss; new connection only; follow no redirects or authentication requests.
        val client = OkHttpClient.Builder()
            .dns(object : Dns {
                override fun lookup(hostname: String): List<java.net.InetAddress> =
                    network.getAllByName(hostname).toList()
            })
            .socketFactory(network.socketFactory)
            .connectionPool(ConnectionPool(0, 1, TimeUnit.SECONDS))
            .proxy(Proxy.NO_PROXY)
            .followRedirects(false)
            .followSslRedirects(false)
            .retryOnConnectionFailure(false)
            .callTimeout(8, TimeUnit.SECONDS)
            .build()
        try {
            val request = Request.Builder().url(endpoint).header("Accept", "application/json").build()
            val result = executeUpdateHttp(client, request) { response ->
                if (!response.isSuccessful) throw IOException("Lookup unavailable")
                val body = response.body ?: throw IOException("Lookup unavailable")
                if (body.contentLength() > maxBytes) throw IOException("Answer too large")
                val bounded = response.peekBody(maxBytes + 1)
                if (bounded.contentLength() > maxBytes) throw IOException("Answer too large")
                val reader = org.json.JSONTokener(bounded.string())
                val json = reader.nextValue() as? JSONObject ?: throw IOException("Invalid response")
                if (reader.nextClean() != '\u0000') throw IOException("Invalid response")
                ExitIpResult.parse(json.opt("ip") as? String, json.opt("country_code") as? String,
                    System.currentTimeMillis())
            }
            return result
        } finally {
            client.connectionPool.evictAll()
            client.dispatcher.executorService.shutdown()
        }
    }

    /** Snapshot identity before the bounded foreground attempt; no external network I/O here. */
    suspend fun homeScope(context: Context, watch: ExitIpHomeMemory.Watch, profile: String,
                          mode: String, node: String): Pair<ExitIpHomeScope, Long>? = withContext(Dispatchers.IO) {
        val generation = watch.generation.get()
        val net = currentVpn(context, watch.manager) ?: return@withContext null
        val session = StatusClient(context).currentStatus()?.takeIf { it.tun == true }?.generation ?: return@withContext null
        val scope = ExitIpHomeScope(BuildConfig.CORE_ENGINE, profile, mode, node, session, net.networkHandle)
        (scope to generation).takeIf { scope.matches(scope) && generation == watch.generation.get() &&
            currentVpn(context, watch.manager) == net }
    }

    suspend fun observeHome(context: Context, watch: ExitIpHomeMemory.Watch, attempt: HomeIpAttempt,
                            ticket: HomeExitIpAttemptGate.Preflight, mayPublish: () -> Boolean): Boolean {
        if (!mayPublish() || watch.attemptEpoch != attempt.watchEpoch) return false
        val result = lookup(context, watch, attempt, ticket) ?: return false
        if (!mayPublish()) return false
        return ExitIpHomeMemory.publish(watch, result.scope, result.generation, result.value)
    }
}
