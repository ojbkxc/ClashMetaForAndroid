package com.github.kr328.clash

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.os.Process
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import com.github.kr328.clash.remote.StatusClient
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.remote.Broadcasts
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.service.model.HomeRouteReadback
import com.github.kr328.clash.util.withClash
import com.github.kr328.clash.util.withProfile
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import okhttp3.ConnectionPool
import okhttp3.Dns
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.IOException
import java.net.Proxy
import java.text.DateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.TimeUnit

/** A one-shot, explicitly confirmed observation; no saved IP, background refresh or direct fallback. */
internal object ExitIpDialog {
    private const val endpoint = "https://api.ip.sb/geoip"
    private const val maxBytes = 16384L

    fun show(activity: AppCompatActivity) {
        if (!activity.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) return
        MaterialAlertDialogBuilder(activity)
            .setTitle(R.string.exit_ip_title)
            .setMessage(R.string.exit_ip_consent)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(R.string.exit_ip_detect) { _, _ -> detect(activity) }
            .show()
    }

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

    private data class PathScope(val network: Network, val route: RouteScope, val generation: Long)
    private data class Observed(val value: ExitIpResult, val generation: Long)
    private suspend fun lookup(context: Context, generation: AtomicLong): Observed? = withContext(Dispatchers.IO) {
        val manager = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) { generation.incrementAndGet() }
            override fun onLost(network: Network) { generation.incrementAndGet() }
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                generation.incrementAndGet()
            }
        }
        if (Build.VERSION.SDK_INT < 30) return@withContext null
        manager.registerDefaultNetworkCallback(callback)
        try {
            kotlinx.coroutines.delay(200)
            var observedGeneration = -1L
            val value = observeExitIp(snapshot = snapshot@{
                val before = generation.get()
                val network = currentVpn(context, manager) ?: return@snapshot null
                val route = routeScope(context) ?: return@snapshot null
                if (before == generation.get() && currentVpn(context, manager) == network)
                    PathScope(network, route, before) else null
            }, fetch = { scope ->
                observedGeneration = scope.generation
                if (generation.get() == scope.generation) fetch(scope.network) else null
            })
            value?.takeIf { observedGeneration == generation.get() }?.let { Observed(it, observedGeneration) }
        } finally {
            manager.unregisterNetworkCallback(callback)
        }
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

    private fun detect(activity: AppCompatActivity) {
        if (!activity.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) return
        val progress = MaterialAlertDialogBuilder(activity).setTitle(R.string.exit_ip_title)
            .setMessage(R.string.exit_ip_checking).setNegativeButton(android.R.string.cancel, null).create()
        val generation = AtomicLong()
        val broadcasts = object : Broadcasts.Observer {
            override fun onServiceRecreated() { generation.incrementAndGet() }
            override fun onStarted() { generation.incrementAndGet() }
            override fun onStopped(cause: String?) { generation.incrementAndGet() }
            override fun onProfileChanged() { generation.incrementAndGet() }
            override fun onProfileLoaded() { generation.incrementAndGet() }
            override fun onProfileUpdateCompleted(uuid: UUID?) { generation.incrementAndGet() }
            override fun onProfileUpdateFailed(uuid: UUID?, reason: String?) { generation.incrementAndGet() }
        }
        val observer = object : DefaultLifecycleObserver {
            override fun onStop(owner: LifecycleOwner) { progress.dismiss() }
        }
        val job = activity.lifecycleScope.launch(start = kotlinx.coroutines.CoroutineStart.LAZY) {
            val observed = try {
                lookup(activity.applicationContext, generation)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                null
            }
            if (!progress.isShowing || !activity.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) return@launch
            activity.lifecycle.removeObserver(observer)
            Remote.broadcasts.removeObserver(broadcasts)
            progress.setOnDismissListener(null)
            progress.dismiss()
            val result = observed?.takeIf { it.generation == generation.get() }?.value
            val message = if (result == null) activity.getString(R.string.exit_ip_unknown) else {
                val region = result.country?.let { Locale("", it).displayCountry }
                    ?: activity.getString(R.string.exit_ip_region_unknown)
                activity.getString(R.string.exit_ip_result, result.address,
                    if (result.ipv6) "IPv6" else "IPv4", region,
                    DateFormat.getDateTimeInstance().format(Date(result.measuredAt)))
            }
            val report = MaterialAlertDialogBuilder(activity).setTitle(R.string.exit_ip_title).setMessage(message)
                .setPositiveButton(android.R.string.ok, null).create()
            val dismissObserver = object : DefaultLifecycleObserver {
                override fun onStop(owner: LifecycleOwner) { report.dismiss() }
            }
            activity.lifecycle.addObserver(dismissObserver)
            report.setOnDismissListener { activity.lifecycle.removeObserver(dismissObserver) }
            report.show()
        }
        // Cancel actual HTTP call if the operation or activity closes.
        activity.lifecycle.addObserver(observer)
        Remote.broadcasts.addObserver(broadcasts)
        progress.setOnDismissListener {
            activity.lifecycle.removeObserver(observer)
            Remote.broadcasts.removeObserver(broadcasts)
            job.cancel()
        }
        progress.show()
        job.start()
    }
}
