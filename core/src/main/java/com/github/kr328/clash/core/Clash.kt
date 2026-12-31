package com.github.kr328.clash.core

import com.github.kr328.clash.core.bridge.*
import com.github.kr328.clash.core.model.*
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.core.rust.RustControl
import com.github.kr328.clash.core.rust.RustTrafficCaptureRequest
import com.github.kr328.clash.core.go.GoConnectionDetailsReader
import com.github.kr328.clash.core.rust.RustEngineRuntime
import com.github.kr328.clash.core.rust.RustModeOverrides
import com.github.kr328.clash.core.rust.RustPurposePrepared
import com.github.kr328.clash.core.rust.RustPurposeLoadedReceipt
import com.github.kr328.clash.core.rust.RustNodeShares
import com.github.kr328.clash.core.rust.RustNodeShareRuntime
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
    val isRust: Boolean get() = BuildConfig.CORE_ENGINE == "rust"
    // Candidate integration only. This is deliberately NOT a live capability
    // receipt. Enable solely after the authorized service transaction, ARM64
    // JNI/R8 tests and real Android identity/TUN verification are complete.
    private const val RUST_PURPOSE_WIRING_ENABLED = false
    val rustPurposeWiringEnabled: Boolean get() = isRust && RUST_PURPOSE_WIRING_ENABLED
    private fun unsupported(feature: String): Nothing =
        throw ClashException("Rust 版暂不支持：$feature")
    private inline fun result(block: () -> Unit) = CompletableDeferred<Unit>().apply {
        try { block(); complete(Unit) } catch (e: Exception) { completeExceptionally(e) }
    }

    /** Validating a staging folder does not expose its prepared credentials to callers. */
    fun validateRustProfile(path: File) {
        RustProfile.read(path)
    }
    private fun stageGeoFile(source: File, target: File) {
        if (!source.isFile || source.length() <= 0L) return
        if (target.isFile && target.length() == source.length() && target.lastModified() == source.lastModified()) return
        val home = target.parentFile ?: return
        val temp = File.createTempFile(".${target.name}-", ".part", home)
        try {
            source.inputStream().use { input -> temp.outputStream().use { input.copyTo(it) } }
            temp.setLastModified(source.lastModified())
            if (!temp.renameTo(target)) temp.delete()
        } catch (_: Exception) {
            temp.delete()
        }
    }

    private fun stageBundledGeoFiles(home: File) {
        val clashDir = Global.application.filesDir.resolve("clash")
        if (!clashDir.isDirectory) return
        if (!home.isDirectory && !home.mkdirs()) return
        stageGeoFile(clashDir.resolve("geosite.dat"), home.resolve("geosite.dat"))
        val mmdbSource = listOf("Country.mmdb", "country.mmdb")
            .map { clashDir.resolve(it) }
            .firstOrNull { it.isFile && it.length() > 0L }
        if (mmdbSource != null) {
            stageGeoFile(mmdbSource, home.resolve("Country.mmdb"))
        }
    }

    fun startRustProfile(path: File, ipv6: Boolean, shareLocalFile: Boolean = false) {
        RustNodeShareRuntime.shares.clear()
        // ProfileProcessor.edit holds the private profile file stable during
        // preparation. Bind the exact original bytes before/after validation
        // and the bytes actually staged into the successful Rust runtime.
        val before = if (shareLocalFile) RustNodeShares.digestFile(path.resolve("config.yaml")) else null
        val yaml = RustProfile.read(path)
        val after = if (before != null) RustNodeShares.digestFile(path.resolve("config.yaml")) else null
        val mode = RustProfile.mode()
        val home = Global.application.noBackupFilesDir.resolve("rust-runtime").resolve(path.name).resolve("meow")
        stageBundledGeoFiles(home)
        val expectedPreparedDigest = if (before != null && before == after)
            RustNodeShares.digestBytes(yaml.toByteArray(Charsets.UTF_8)) else null
        val startup = RustEngineRuntime.start(home, yaml, mode, ipv6)
        if (before != null && expectedPreparedDigest != null) {
            // Startup proved the actual staged bytes before native readiness;
            // the private credential-bearing copy has already been deleted.
            RustNodeShareRuntime.shares.bind(startup, path, before, expectedPreparedDigest)
        }
    }

    /** Internal service-only candidate path; currently unused by the normal
     * loader. It never bypasses source/profile binding or the original share
     * permission. Call under ProfileProcessor.edit with a trusted compiler result. */
    fun startRustProfileWithPurpose(
        path: File, ipv6: Boolean, prepared: RustPurposePrepared, shareLocalFile: Boolean = false,
    ) {
        check(rustPurposeWiringEnabled && !RustEngineRuntime.isRunning()) { "Rust 分流候选尚未启用或内核状态无法验证" }
        val canonical = path.canonicalFile
        check(canonical.name == prepared.profileId && canonical.resolve("config.yaml").canonicalFile ==
            canonical.resolve("config.yaml") &&
            RustNodeShares.digestFile(canonical.resolve("config.yaml")) == prepared.sourceDigest) {
            "Rust 分流订阅已变更，请重新选择"
        }
        RustNodeShareRuntime.shares.clear()
        val mode = RustProfile.mode().ifEmpty { prepared.plan.mode }
        val home = Global.application.noBackupFilesDir.resolve("rust-runtime").resolve(canonical.name).resolve("meow")
        stageBundledGeoFiles(home)
        val startup = RustEngineRuntime.startWithPurpose(home, prepared, mode, ipv6)
        try {
            check(RustNodeShares.digestFile(canonical.resolve("config.yaml")) == prepared.sourceDigest) {
                "Rust 分流订阅已变更，请重新连接"
            }
            if (shareLocalFile) {
                RustNodeShareRuntime.shares.bind(startup, canonical, prepared.sourceDigest, prepared.plan.runtimeDigest)
            }
        } catch (_: Exception) {
            RustEngineRuntime.stop()
            throw IllegalStateException("Rust 分流订阅无法验证，连接已停止")
        }
    }

    /** Query only the currently attached verified candidate. A changed
     * source/profile/revision cannot borrow an older engine's receipt. */
    fun queryRustPurposeReceipt(path: File, revision: String, sourceDigest: String): RustPurposeLoadedReceipt? {
        if (!rustPurposeWiringEnabled || RustNodeShares.digestFile(path.resolve("config.yaml")) != sourceDigest) return null
        return RustEngineRuntime.purposeReceipt(path.name, revision, sourceDigest)?.takeIf {
            RustNodeShares.digestFile(path.resolve("config.yaml")) == sourceDigest
        }
    }

    enum class OverrideSlot {
        Persist, Session
    }

    private val ConfigurationOverrideJson = Json {
        ignoreUnknownKeys = true
        encodeDefaults = false
    }

    fun reset() {
        if (isRust) {
            RustTraffic.reset()
            return RustEngineRuntime.stop()
        }
        Bridge.nativeReset()
    }

    fun forceGc() {
        if (isRust) return
        Bridge.nativeForceGc()
    }

    fun suspendCore(suspended: Boolean) {
        if (isRust) return
        Bridge.nativeSuspend(suspended)
    }

    fun queryTunnelState(): TunnelState {
        if (isRust) return RustControl.queryTunnelState()
        val json = Bridge.nativeQueryTunnelState()

        return Json.decodeFromString(TunnelState.serializer(), json)
    }

    fun queryTrafficNow(): Traffic {
        if (isRust) return RustTraffic.now()
        return Bridge.nativeQueryTrafficNow()
    }

    /** Bounded per-profile ranking. Raw tracker metadata never crosses Binder. */
    fun queryActiveTrafficRanking(
        profileId: String, generation: Long, siteForHost: (String) -> String,
        historyCapture: RustTrafficCaptureRequest? = null,
        verifyApplication: (String, Int?) -> Boolean,
    ): ActiveTrafficRanking = if (isRust) {
        RustControl.trafficRanking(profileId, generation, siteForHost, historyCapture, verifyApplication)
    } else {
        ActiveTrafficReducer.reduce(Bridge.nativeActiveTrafficSnapshot(), profileId, generation,
            verifyApplication = verifyApplication)
    }

    /** Only authenticated, current, foreground service observation; no history. */
    fun queryActiveConnectionDetails(
        expected: ConnectionScope, currentScope: () -> ConnectionScope?,
        previous: ActiveConnectionSnapshot?, verifyApplication: (String, Int?) -> Boolean,
        ensureActive: () -> Unit,
    ): ConnectionSnapshotResult {
        ensureActive()
        if (android.os.Looper.myLooper() == android.os.Looper.getMainLooper())
            return ConnectionSnapshotResult.Unsupported
        if (currentScope() != expected) return ConnectionSnapshotResult.Stale
        val elapsed = android.os.SystemClock::elapsedRealtimeNanos
        return if (isRust) {
            RustControl.activeConnectionDetails(expected, currentScope, previous,
                verifyApplication, ensureActive, elapsed)
        } else {
            // The Go bridge also refuses import-only and unready native modes.
            GoConnectionDetailsReader(Bridge::nativeActiveConnectionSnapshot, elapsed)
                .read(expected, true, currentScope, previous, verifyApplication, ensureActive)
        }
    }

    fun queryTrafficTotal(): Traffic {
        if (isRust) return RustTraffic.total()
        return Bridge.nativeQueryTrafficTotal()
    }

    /** One bounded Rust counter read. Caller owns actual ready scope and
     * checks native liveness before/after; no rate baseline or network I/O. */
    fun queryRustHomeTrafficTotal(): Traffic? =
        if (isRust) RustTraffic.checkedHomeTotal(RustEngineRuntime.trafficTotals()) else null

    // A DNS change accompanying a physical handoff must update the
    // resolver and reset the old path in one synchronous native call.
    fun notifyDnsChanged(dns: List<String>, resetConnections: Boolean = false) {
        if (isRust) { RustEngineRuntime.setSystemDns(dns); if (resetConnections) rustNetworkChanged(); return }
        Bridge.nativeNotifyDnsChanged(dns.toSet().joinToString(separator = ","), resetConnections)
    }

    /** Bind only dedicated direct-node probe sockets. Null retires the physical path. */
    private var nodeProbeOwner: Any? = null

    @Synchronized
    fun claimNodeProbeNetwork(owner: Any) {
        if (isRust) return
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

    private val networkSerial = java.util.concurrent.atomic.AtomicLong()
    private fun rustNetworkChanged() = RustEngineRuntime.networkChanged("network-" + networkSerial.incrementAndGet())
    fun notifyNetworkChanged() {
        if (isRust) return rustNetworkChanged()
        Bridge.nativeNotifyNetworkChanged()
    }

    fun notifyTimeZoneChanged(name: String, offset: Int) {
        if (isRust) return
        Bridge.nativeNotifyTimeZoneChanged(name, offset)
    }

    fun notifyInstalledAppsChanged(uids: List<Pair<Int, String>>) {
        if (isRust) return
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
        querySocketUid: (protocol: Int, source: InetSocketAddress, target: InetSocketAddress) -> Int,
        queryVerifiedAppOwnerUid: (Int, InetSocketAddress, InetSocketAddress, String, String) -> Int = { _, _, _, _, _ -> -1 }
    ) {
        if (isRust) unsupported("Go TUN")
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

            override fun verifiedAppOwnerUid(protocol: Int, source: String, target: String, profileId: String, revision: String): Int {
                if (Build.VERSION.SDK_INT < 29) return -1
                val src = parseNumericSocketAddress(source, InetAddresses::parseNumericAddress) ?: return -1
                val dst = parseNumericSocketAddress(target, InetAddresses::parseNumericAddress) ?: return -1
                return queryVerifiedAppOwnerUid(protocol, src, dst, profileId, revision)
            }
        })
        check(status == 0) { "Unable to start VPN tunnel" }
    }

    fun stopTun() {
        if (isRust) return RustEngineRuntime.stop()
        Bridge.nativeStopTun()
    }

    fun startHttp(listenAt: String): String? {
        if (isRust) unsupported("系统 HTTP 代理，请在网络设置中关闭后重试")
        return Bridge.nativeStartHttp(listenAt)
    }

    fun stopHttp() {
        if (isRust) return
        Bridge.nativeStopHttp()
    }

    fun queryGroupNames(excludeNotSelectable: Boolean): List<String> {
        if (isRust) return RustControl.queryGroupNames(excludeNotSelectable)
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
        if (isRust) return RustControl.queryGroup(name, sort)
        return Bridge.nativeQueryGroup(name, sort.name)
            ?.let { Json.Default.decodeFromString(ProxyGroup.serializer(), it) }
            ?: ProxyGroup("Unknown", emptyList(), "")
    }

    fun queryProxyGroupSelections(parent: String, names: List<String>): List<String> {
        if (isRust) return RustControl.queryProxyGroupSelections(parent, names)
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

    /** Local display metadata from the installed primary, without starting a tunnel. */
    fun queryHomeRegionNames(path: File): List<String>? = runCatching {
        val json = Bridge.nativeQueryHomeRegionNames(path.absolutePath)
        if (json.isEmpty()) return null
        Json.Default.decodeFromString(JsonArray.serializer(), json).map {
            require(it.jsonPrimitive.isString)
            it.jsonPrimitive.content
        }
    }.getOrNull()

    fun querySelectedHomeProxy(group: String): Proxy? =
        if (isRust) RustControl.querySelectedHomeProxy(group) else Bridge.nativeQuerySelectedHomeProxy(group)
            ?.let { Json.Default.decodeFromString(Proxy.serializer(), it) }

    fun healthCheck(name: String): CompletableDeferred<Unit> {
        if (isRust) return result { RustControl.healthCheck(name) }
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeHealthCheck(this, name)
        }
    }

    fun retestNode(name: String, id: String, combined: Boolean = false): CompletableDeferred<Unit> =
        if (isRust) result { unsupported("节点入口测速") } else CompletableDeferred<Unit>().apply { Bridge.nativeRetestNode(this, name, id, combined) }

    fun healthCheckAll() {
        if (isRust) return RustControl.healthCheckAll()
        Bridge.nativeHealthCheckAll()
    }

    fun patchSelector(selector: String, name: String): Boolean {
        if (isRust) return RustControl.patchSelector(selector, name)
        return Bridge.nativePatchSelector(selector, name)
    }

    fun fetchAndValid(
        path: File,
        url: String,
        force: Boolean,
        caller: kotlinx.coroutines.Job? = null,
        reportStatus: (FetchStatus) -> Unit
    ): CompletableDeferred<Unit> {
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeFetchAndValid(
                object : OwnedFetch {
                    override val owner = caller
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
        if (isRust) return result { unsupported("直接载入 Go 配置") }
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeLoad(this, path.absolutePath)
        }
    }

    fun loadWithPurposeRoutes(path: File, policyJSON: String): CompletableDeferred<Unit> =
        if (isRust) result { unsupported("本地补充分流") } else CompletableDeferred<Unit>().apply {
            Bridge.nativeLoadPurposeRoutes(this, path.absolutePath, policyJSON)
        }

    fun queryPurposeRoutes(): String = if (isRust) unsupported("本地补充分流") else Bridge.nativeQueryPurposeRoutes()
    fun queryNodeShare(path: File, group: String, id: String): String =
        if (isRust) RustNodeShareRuntime.shares.query(path, group, id) else Bridge.nativeQueryNodeShare(path.absolutePath, group, id)
    fun exportNodeShare(path: File, group: String, id: String, ticket: String): String =
        if (isRust) RustNodeShareRuntime.shares.export(path, group, id, ticket) else Bridge.nativeExportNodeShare(path.absolutePath, group, id, ticket)

    fun queryProviders(): List<Provider> {
        if (isRust) return RustControl.queryProviders()
        val providers =
            Json.Default.decodeFromString(JsonArray.serializer(), Bridge.nativeQueryProviders())

        return List(providers.size) {
            Json.Default.decodeFromJsonElement(Provider.serializer(), providers[it])
        }
    }

    fun updateProvider(type: Provider.Type, name: String): CompletableDeferred<Unit> {
        if (isRust) return result { RustControl.updateProvider(type, name) }
        return CompletableDeferred<Unit>().apply {
            Bridge.nativeUpdateProvider(this, type.toString(), name)
        }
    }

    fun queryOverride(slot: OverrideSlot): ConfigurationOverride {
        return try {
            ConfigurationOverrideJson.decodeFromString(
                ConfigurationOverride.serializer(),
                if (isRust) RustModeOverrides.store.read(slot == OverrideSlot.Persist)
                else Bridge.nativeReadOverride(slot.ordinal)
            )
        } catch (e: Exception) {
            ConfigurationOverride()
        }
    }

    fun patchOverride(slot: OverrideSlot, configuration: ConfigurationOverride) {
        if (isRust) {
            val encoded = ConfigurationOverrideJson.encodeToString(ConfigurationOverride.serializer(), configuration)
            // Read the old mode-only settings before any write and persist
            // only after actual Meow mode acceptance/readback for a live session.
            return RustModeOverrides.store.patch(slot == OverrideSlot.Persist, encoded) { mode ->
                RustEngineRuntime.setModeIfRunning(if (mode == "rule") TunnelState.Mode.Rule else TunnelState.Mode.Global)
            }
        }
        Bridge.nativeWriteOverride(
            slot.ordinal,
            ConfigurationOverrideJson.encodeToString(
                ConfigurationOverride.serializer(),
                configuration
            )
        )
    }

    fun clearOverride(slot: OverrideSlot) {
        if (isRust) return RustModeOverrides.store.clear(slot == OverrideSlot.Persist)
        Bridge.nativeClearOverride(slot.ordinal)
    }

    fun queryConfiguration(): UiConfiguration {
        if (isRust) unsupported("Go 界面配置快照")
        return Json.Default.decodeFromString(
            UiConfiguration.serializer(),
            Bridge.nativeQueryConfiguration()
        )
    }

    fun clearNetworkDiagnostics() {
        if (isRust) unsupported("Rust 内核诊断缓存清理")
        Bridge.nativeClearNetworkDiagnostics()
    }

    fun subscribeLogcat(): ReceiveChannel<LogMessage> {
        if (isRust) unsupported("内核日志捕获")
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