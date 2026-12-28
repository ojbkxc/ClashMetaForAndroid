package com.github.kr328.clash.core

import com.github.kr328.clash.core.bridge.*
import com.github.kr328.clash.core.model.*
import android.net.InetAddresses
import android.os.Build
import com.github.kr328.clash.core.util.parseNumericSocketAddress
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonPrimitive
import java.io.File
import java.net.InetSocketAddress

object Clash {
    enum class OverrideSlot {
        Persist, Session
    }

    private val ConfigurationOverrideJson = Json {
        ignoreUnknownKeys = true
        encodeDefaults = false
    }

    fun reset() {
        Bridge.nativeReset()
    }

    fun forceGc() {
        Bridge.nativeForceGc()
    }

    fun suspendCore(suspended: Boolean) {
        Bridge.nativeSuspend(suspended)
    }

    fun queryTunnelState(): TunnelState {
        val json = Bridge.nativeQueryTunnelState()

        return Json.decodeFromString(TunnelState.serializer(), json)
    }

    fun queryTrafficNow(): Traffic {
        return Bridge.nativeQueryTrafficNow()
    }

    fun queryTrafficTotal(): Traffic {
        return Bridge.nativeQueryTrafficTotal()
    }

    // A DNS change accompanying a physical handoff must update the
    // resolver and reset the old path in one synchronous native call.
    fun notifyDnsChanged(dns: List<String>, resetConnections: Boolean = false) {
        Bridge.nativeNotifyDnsChanged(dns.toSet().joinToString(separator = ","), resetConnections)
    }

    /** Bind only dedicated direct-node probe sockets. Null retires the physical path. */
    private var nodeProbeOwner: Any? = null

    @Synchronized
    fun claimNodeProbeNetwork(owner: Any) {
        nodeProbeOwner = owner
        Bridge.nativeClearNodeProbeNetwork()
    }

    @Synchronized
    fun setNodeProbeNetwork(owner: Any, callback: NodeProbeNetwork?) {
        if (nodeProbeOwner !== owner) return
        if (callback == null) Bridge.nativeClearNodeProbeNetwork()
        else Bridge.nativeSetNodeProbeNetwork(callback)
    }

    @Synchronized
    fun releaseNodeProbeNetwork(owner: Any) {
        if (nodeProbeOwner !== owner) return
        nodeProbeOwner = null
        Bridge.nativeClearNodeProbeNetwork()
    }

    fun notifyNetworkChanged() {
        Bridge.nativeNotifyNetworkChanged()
    }

    fun notifyTimeZoneChanged(name: String, offset: Int) {
        Bridge.nativeNotifyTimeZoneChanged(name, offset)
    }

    fun notifyInstalledAppsChanged(uids: List<Pair<Int, String>>) {
        val uidList = uids.joinToString(separator = ",") { "${it.first}:${it.second}" }

        Bridge.nativeNotifyInstalledAppChanged(uidList)
    }

    /** Borrow [fd] synchronously; JNI duplicates it before native ownership transfer. */
    fun startTun(
        fd: Int,
        stack: String,
        gateway: String,
        portal: String,
        dns: String,
        markSocket: (Int) -> Boolean,
        querySocketUid: (protocol: Int, source: InetSocketAddress, target: InetSocketAddress) -> Int
    ) {
        val protect = markSocket
        val status = Bridge.nativeStartTun(fd, stack, gateway, portal, dns, object : TunInterface {
            override fun markSocket(fd: Int): Boolean = protect(fd)

            override fun querySocketUid(protocol: Int, source: String, target: String): Int {
                // Earlier Android versions use the native /proc lookup.
                // getConnectionOwnerUid expects numeric IPs in API 29+.
                if (Build.VERSION.SDK_INT < 29) return -1
                val src = parseNumericSocketAddress(source, InetAddresses::parseNumericAddress) ?: return -1
                val dst = parseNumericSocketAddress(target, InetAddresses::parseNumericAddress) ?: return -1
                return querySocketUid(protocol, src, dst)
            }
        })
        check(status == 0) { "Unable to start VPN tunnel" }
    }

    fun stopTun() {
        Bridge.nativeStopTun()
    }

    fun startHttp(listenAt: String): String? {
        return Bridge.nativeStartHttp(listenAt)
    }

    fun stopHttp() {
        Bridge.nativeStopHttp()
    }

    fun queryGroupNames(excludeNotSelectable: Boolean): List<String> {
        val names = Json.Default.decodeFromString(
            JsonArray.serializer(),
            Bridge.nativeQueryGroupNames(excludeNotSelectable)
        )

        return names.map {
            require(it.jsonPrimitive.isString)

            it.jsonPrimitive.content
        }
    }

    fun queryGroup(name: String, sort: ProxySort): ProxyGroup {
        return Bridge.nativeQueryGroup(name, sort.name)
            ?.let { Json.Default.decodeFromString(ProxyGroup.serializer(), it) }
            ?: ProxyGroup("Unknown", emptyList(), "")
    }

    fun queryProxyGroupSelections(parent: String, names: List<String>): List<String> {
        if (names.isEmpty()) return emptyList()
        val response = Json.Default.decodeFromString(
            JsonArray.serializer(),
            Bridge.nativeQueryProxyGroupSelections(parent, JsonArray(names.map { JsonPrimitive(it) }).toString())
        )
        require(response.size == names.size)
        return response.map {
            require(it.jsonPrimitive.isString)
            it.jsonPrimitive.content
        }
    }

    fun querySelectedHomeProxy(group: String): Proxy? =
        Bridge.nativeQuerySelectedHomeProxy(group)
            ?.let { Json.Default.decodeFromString(Proxy.serializer(), it) }

    fun healthCheck(name: String): CompletableDeferred<Unit> {
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeHealthCheck(this, name)
        }
    }

    fun retestNode(name: String, id: String, combined: Boolean = false): CompletableDeferred<Unit> =
        CompletableDeferred<Unit>().apply { Bridge.nativeRetestNode(this, name, id, combined) }

    fun healthCheckAll() {
        Bridge.nativeHealthCheckAll()
    }

    fun patchSelector(selector: String, name: String): Boolean {
        return Bridge.nativePatchSelector(selector, name)
    }

    fun fetchAndValid(
        path: File,
        url: String,
        force: Boolean,
        reportStatus: (FetchStatus) -> Unit
    ): CompletableDeferred<Unit> {
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeFetchAndValid(
                object : FetchCallback {
                    override fun report(statusJson: String) {
                        reportStatus(
                            Json.Default.decodeFromString(
                                FetchStatus.serializer(),
                                statusJson
                            )
                        )
                    }

                    override fun complete(error: String?) {
                        if (error != null)
                            completeExceptionally(ClashException(error))
                        else
                            complete(Unit)
                    }
                },
                path.absolutePath,
                url,
                force
            )
        }
    }

    fun load(path: File): CompletableDeferred<Unit> {
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeLoad(this, path.absolutePath)
        }
    }

    fun loadWithPurposeRoutes(path: File, policyJSON: String): CompletableDeferred<Unit> =
        CompletableDeferred<Unit>().apply {
            Bridge.nativeLoadPurposeRoutes(this, path.absolutePath, policyJSON)
        }

    fun queryPurposeRoutes(): String = Bridge.nativeQueryPurposeRoutes()
    fun queryNodeShare(path: File, group: String, id: String): String =
        Bridge.nativeQueryNodeShare(path.absolutePath, group, id)
    fun exportNodeShare(path: File, group: String, id: String, ticket: String): String =
        Bridge.nativeExportNodeShare(path.absolutePath, group, id, ticket)

    fun queryProviders(): List<Provider> {
        val providers =
            Json.Default.decodeFromString(JsonArray.serializer(), Bridge.nativeQueryProviders())

        return List(providers.size) {
            Json.Default.decodeFromJsonElement(Provider.serializer(), providers[it])
        }
    }

    fun updateProvider(type: Provider.Type, name: String): CompletableDeferred<Unit> {
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeUpdateProvider(this, type.toString(), name)
        }
    }

    fun queryOverride(slot: OverrideSlot): ConfigurationOverride {
        return try {
            ConfigurationOverrideJson.decodeFromString(
                ConfigurationOverride.serializer(),
                Bridge.nativeReadOverride(slot.ordinal)
            )
        } catch (e: Exception) {
            ConfigurationOverride()
        }
    }

    fun patchOverride(slot: OverrideSlot, configuration: ConfigurationOverride) {
        Bridge.nativeWriteOverride(
            slot.ordinal,
            ConfigurationOverrideJson.encodeToString(
                ConfigurationOverride.serializer(),
                configuration
            )
        )
    }

    fun clearOverride(slot: OverrideSlot) {
        Bridge.nativeClearOverride(slot.ordinal)
    }

    fun queryConfiguration(): UiConfiguration {
        return Json.Default.decodeFromString(
            UiConfiguration.serializer(),
            Bridge.nativeQueryConfiguration()
        )
    }

    fun clearNetworkDiagnostics() = Bridge.nativeClearNetworkDiagnostics()

    fun subscribeLogcat(): ReceiveChannel<LogMessage> {
        return Channel<LogMessage>(32).apply {
            Bridge.nativeSubscribeLogcat(object : LogcatInterface {
                override fun received(jsonPayload: String): Int {
                    val result = trySend(Json.decodeFromString(LogMessage.serializer(), jsonPayload))
                    return when {
                        result.isSuccess -> 0
                        result.isClosed -> 1
                        else -> 2
                    }
                }
            })
        }
    }
}