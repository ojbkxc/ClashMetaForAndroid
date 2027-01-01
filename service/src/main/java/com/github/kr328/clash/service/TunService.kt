package com.github.kr328.clash.service

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.common.log.TunDiagnosticStage as TS
import com.github.kr328.clash.common.log.traceTunEstablish
import com.github.kr328.clash.common.log.traceTunOperation

import android.annotation.TargetApi
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ProxyInfo
import android.net.VpnService
import android.os.Build
import com.github.kr328.clash.common.compat.pendingIntentFlags
import com.github.kr328.clash.common.compat.registerReceiverCompat
import com.github.kr328.clash.common.constants.Components
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.constants.Permissions
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.service.clash.clashRuntime
import com.github.kr328.clash.service.clash.module.*
import com.github.kr328.clash.service.model.AccessControlMode
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.cancelAndJoinBlocking
import com.github.kr328.clash.service.util.parseCIDR
import com.github.kr328.clash.service.util.sendClashStopped
import com.github.kr328.clash.service.util.shouldReclaimForMemoryPressure
import kotlinx.coroutines.*
import kotlinx.coroutines.selects.select

class TunService : VpnService(), CoroutineScope by CoroutineScope(Dispatchers.Default) {
    private val self: TunService
        get() = this

    @Volatile private var reason: String? = null
    private var stopReceiverRegistered = false
    private val stopReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == Intents.ACTION_CLASH_REQUEST_STOP) {
                TS.STOP_BROADCAST_RECEIVED.record()
                requestShutdown()
            }
        }
    }

    private val runtime = clashRuntime(onFinished = ::onRuntimeFinished) {
        TS.RUNTIME_ENTERED.record()
        val store = ServiceStore(self)
        // Same exact compatibility predicate as the existing settings
        // repair entry. No automatic changes to saved VPN options.
        if (Clash.isRust) check(!store.needsRustNetworkRepair) { RustVpnStartIssue.NETWORK_SETTINGS }

        // Native resources belong to this parent even if an asynchronous child
        // never reaches its first instruction before cancellation.
        val tun = TunModule(self)
        withTunLifetime(close = {
            StatusProvider.quiesce(self)
            traceTunOperation(TS.CLEANUP_STARTED, TS.CLEANUP_RETURNED, TS.CLEANUP_EXCEPTION) {
                tun.close()
            }
        }, preservePrimary = Clash.isRust,
            recordCleanupFailure = { D.record(D.Source.TUN, D.Event.SERVICE_FAILED, D.Level.ERROR) }) {
            val network = install(NetworkObserveModule(self))

            if (store.dynamicNotification)
                install(DynamicNotificationModule(self))
            else
                install(StaticNotificationModule(self))

            if (!Clash.isRust) {
                // Meow resolves app owners on demand through the VpnService callback;
                // do not build a Go UID cache or claim the Go screen-suspend behavior.
                install(AppListCacheModule(self))
                install(TimeZoneModule(self))
                install(SuspendModule(self))
            }

            currentCoroutineContext().ensureActive()
            if (!Clash.isRust) tun.open()
            currentCoroutineContext().ensureActive()
            // Avoid racing the physical DNS publisher against the synchronous
            // Rust validation/start monitor. Timeout is not an admission gate.
            if (Clash.isRust) {
                network.awaitInitialSystemDns()
                currentCoroutineContext().ensureActive()
            }
            // Native TUN must have accepted the socket before a profile can signal ready.
            val config = install(ConfigurationModule(self, attachRust = { tun.open() }, detachRust = { Clash.stopTun() }))

            while (isActive) {
                val quit = select<Boolean> {
                    config.onEvent {
                        val stop = config.stopAfterFailure(it)
                        if (stop) reason = it.message
                        stop
                    }
                    network.onEvent { n ->
                        if (Build.VERSION.SDK_INT in 22..28) @TargetApi(22) {
                            val accepted = updateLegacyUnderlyingNetwork(n) { candidate ->
                                setUnderlyingNetworks(candidate?.let { arrayOf(it) })
                            }
                            if (!accepted) {
                                // A late callback or a revoked VPN may reject the update.
                                // Do not disconnect or retry service startup here.
                                Log.w("VPN underlying network update rejected")
                            }
                        }

                        false
                    }
                }

                if (quit) break
            }
        }
    }

    override fun onCreate() {
        super.onCreate()

        if (!StatusProvider.claim(this)) {
            TS.OWNER_REJECTED.record()
            return stopSelf()
        }

        // Register before announcing foreground startup. Waiting for a runtime
        // child to run lost disconnect broadcasts during slow startup.
        registerReceiverCompat(
            stopReceiver,
            IntentFilter(Intents.ACTION_CLASH_REQUEST_STOP),
            Permissions.RECEIVE_SELF_BROADCASTS
        )
        stopReceiverRegistered = true

        StaticNotificationModule.createNotificationChannel(this)
        StaticNotificationModule.notifyLoadingNotification(this)

        runtime.launch()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Preserve Android's normal service restart behavior; all failed
        // runtime starts explicitly stopSelf(), including boot restoration.
        return super.onStartCommand(intent, flags, startId)
    }

    private fun onRuntimeFinished(failure: Exception?) {
        // The owner may have been released while native teardown ran. A
        // stale completion must not withdraw the replacement's readiness.
        if (!StatusProvider.quiesce(this, clearRestartPreference = failure != null || reason != null)) return
        try {
            if (failure != null) {
                reason = reason ?: if (Clash.isRust) RustVpnStartIssue.runtimeReason(failure.message)
                    else failure.message ?: "VPN runtime failed"
                TS.RUNTIME_EXCEPTION.record()
                D.recordServiceException(D.Source.TUN, failure)
                Log.e("Create clash runtime failed")
            }
        } finally {
            stopSelf()
        }
    }

    private fun requestShutdown() {
        // Revocation may arrive on a Binder thread. Withdraw readiness and the
        // owner's restart preference immediately, even during native startup.
        // Do not wait for native cleanup here or open another VPN on revocation.
        StatusProvider.quiesce(this, clearRestartPreference = true)
        cancel()
        stopSelf()
    }

    override fun onRevoke() {
        TS.REVOKE_CALLBACK.record()
        requestShutdown()
    }

    override fun onDestroy() {
        if (stopReceiverRegistered) {
            unregisterReceiver(stopReceiver)
            stopReceiverRegistered = false
        }
        StatusProvider.quiesce(this)
        cancel()
        // A losing or stale service instance can be destroyed without
        // stopping the active VPN. Keep the journal and stop broadcast on
        // the same owner-checked release transition.
        // An ordinary system service teardown does not revoke the opt-in
        // restore intent. Explicit stops/revocations already clear it; failures
        // also clear it, including configuration or TUN startup failures.
        StatusProvider.release(this, clearRestartPreference = reason != null) {
            D.record(D.Source.TUN, D.Event.SERVICE_STOPPED, if (reason == null) D.Level.INFO else D.Level.WARNING)
            sendClashStopped(reason)
        }

        // The runtime owns native teardown under its global lock. An old
        // service's onDestroy must not call a static stop after a successor
        // has already acquired that lock and installed its own tunnel.
        cancelAndJoinBlocking()

        Log.i(if (reason == null) "TunService destroyed" else "TunService destroyed after failure")

        super.onDestroy()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)

        if (shouldReclaimForMemoryPressure(level)) runtime.requestGc()
    }

    private fun TunModule.open() {
        val store = ServiceStore(self)
        // One startup snapshot, even if the preference changes mid-establish.
        val enabled = if (Clash.isRust) {
            checkNotNull(com.github.kr328.clash.core.rust.RustEngineRuntime.configuredTunIpv6()) {
                "Rust 内核 IPv6 配置未就绪，请重新连接"
            }
        } else store.allowIpv6
        val ipv6 = VpnIpv6Plan.create(enabled, Clash.isRust)

        with(Builder()) {
            // Interface address
            addAddress(TUN_GATEWAY, TUN_SUBNET_PREFIX)
            if (ipv6.enabled) {
                addAddress(TUN_GATEWAY6, TUN_SUBNET_PREFIX6)
            }

            // Route
            if (store.bypassPrivateNetwork) {
                resources.getStringArray(R.array.bypass_private_route).map(::parseCIDR).forEach {
                    addRoute(it.ip, it.prefix)
                }
                if (ipv6.enabled) {
                    resources.getStringArray(R.array.bypass_private_route6).map(::parseCIDR).forEach {
                        addRoute(it.ip, it.prefix)
                    }
                }

                // Route of virtual DNS
                addRoute(TUN_DNS, 32)
                if (ipv6.advertiseIpv6Dns) {
                    addRoute(TUN_DNS6, 128)
                }
            } else {
                addRoute(NET_ANY, 0)
                if (ipv6.enabled) {
                    addRoute(NET_ANY6, 0)
                }
            }

            // Access Control
            when (store.accessControlMode) {
                AccessControlMode.AcceptAll -> Unit
                AccessControlMode.AcceptSelected -> {
                    addAllowedApplication(packageName)
                    (store.accessControlPackages - packageName).forEach {
                        try { addAllowedApplication(it) } catch (_: android.content.pm.PackageManager.NameNotFoundException) {
                            // Uninstalled package: never broaden the saved inclusion list.
                        }
                    }
                }
                AccessControlMode.DenySelected -> {
                    (store.accessControlPackages - packageName).forEach {
                        try { addDisallowedApplication(it) } catch (_: android.content.pm.PackageManager.NameNotFoundException) {
                            // Uninstalled package; other errors must reject VPN startup.
                        }
                    }
                }
            }

            // Blocking
            setBlocking(false)

            // Mtu
            setMtu(if (Clash.isRust) 1500 else TUN_MTU)

            // Session Name
            setSession("Clash")

            // Virtual Dns Server
            addDnsServer(TUN_DNS)
            if (ipv6.advertiseIpv6Dns) {
                addDnsServer(TUN_DNS6)
            }

            // Open MainActivity
            setConfigureIntent(
                PendingIntent.getActivity(
                    self,
                    R.id.nf_vpn_status,
                    Intent().setComponent(Components.MAIN_ACTIVITY),
                    pendingIntentFlags(PendingIntent.FLAG_UPDATE_CURRENT)
                )
            )

            // Metered
            if (Build.VERSION.SDK_INT >= 29) {
                setMetered(false)
            }

            // System Proxy
            if (Build.VERSION.SDK_INT >= 29 && store.systemProxy) {
                val localProxy = listenHttp()
                if (localProxy == null) TS.LOOPBACK_UNAVAILABLE.record()
                localProxy?.let {
                    setHttpProxy(
                        ProxyInfo.buildDirectProxy(
                            it.address.hostAddress,
                            it.port,
                            HTTP_PROXY_BLACK_LIST + if (store.bypassPrivateNetwork) HTTP_PROXY_LOCAL_LIST else emptyList()
                        )
                    )
                }
            }

            if (store.allowBypass) {
                allowBypass()
            }

            val descriptor = traceTunEstablish { establish() }
                ?: throw IllegalStateException("Establish VPN rejected by system")
            // The original belongs to Android/Kotlin until JNI returns.
            // Native start duplicates it only after its callback setup succeeds.
            // Any exception before that boundary still closes the original.
            descriptor.use { pfd ->
                val device = TunModule.TunDevice(
                    fd = pfd.fd,
                    stack = store.tunStackMode,
                    gateway = "$TUN_GATEWAY/$TUN_SUBNET_PREFIX" + if (ipv6.enabled) ",$TUN_GATEWAY6/$TUN_SUBNET_PREFIX6" else "",
                    portal = TUN_PORTAL + if (ipv6.enabled) ",$TUN_PORTAL6" else "",
                    dns = if (store.dnsHijacking) NET_ANY else (TUN_DNS + if (ipv6.advertiseIpv6Dns) ",$TUN_DNS6" else ""),
                )
                traceTunOperation(TS.ATTACH_STARTED, TS.ATTACH_RETURNED, TS.ATTACH_EXCEPTION) {
                    attach(device)
                }
                StatusProvider.tunAttached(self, ipv6.enabled)
            }
        }
    }

    companion object {
        private const val TUN_MTU = 9000
        private const val TUN_SUBNET_PREFIX = 30
        private const val TUN_GATEWAY = "172.19.0.1"
        private const val TUN_SUBNET_PREFIX6 = 126
        private const val TUN_GATEWAY6 = "fdfe:dcba:9876::1"
        private const val TUN_PORTAL = "172.19.0.2"
        private const val TUN_PORTAL6 = "fdfe:dcba:9876::2"
        private const val TUN_DNS = TUN_PORTAL
        private const val TUN_DNS6 = TUN_PORTAL6
        private const val NET_ANY = "0.0.0.0"
        private const val NET_ANY6 = "::"

        private val HTTP_PROXY_LOCAL_LIST: List<String> = listOf(
            "localhost",
            "*.local",
            "127.*",
            "10.*",
            "172.16.*",
            "172.17.*",
            "172.18.*",
            "172.19.*",
            "172.2*",
            "172.30.*",
            "172.31.*",
            "192.168.*"
        )
        private val HTTP_PROXY_BLACK_LIST: List<String> = listOf(
            "*zhihu.com",
            "*zhimg.com",
            "*jd.com",
            "100ime-iat-api.xfyun.cn",
            "*360buyimg.com",
        )
    }
}
