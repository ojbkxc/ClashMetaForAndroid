package com.github.kr328.clash.core.bridge

import android.os.Build
import android.os.Looper
import android.os.ParcelFileDescriptor
import androidx.annotation.Keep
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.CompletableDeferred
import java.io.File

@Keep
object Bridge {
    external fun nativeReset()
    external fun nativeForceGc()
    external fun nativeSuspend(suspend: Boolean)
    external fun nativeQueryTunnelState(): String
    external fun nativeQueryTrafficNow(): Long
    external fun nativeQueryTrafficTotal(): Long
    external fun nativeActiveTrafficSnapshot(): String

    // Service/core owner checks are still required before and after every
    // sample. Never read Go traffic from Rust or synchronously on UI.
    internal fun nativeActiveConnectionSnapshot(): String? = GoConnectionReceipt.read(
        com.github.kr328.clash.core.BuildConfig.CORE_ENGINE,
        Looper.myLooper() == Looper.getMainLooper(),
        ::nativeReadGoActiveConnectionSnapshot,
    )
    @Keep
    private external fun nativeReadGoActiveConnectionSnapshot(): ByteArray?

    internal fun nativeGoRankingHistoryCombined(profile: String, generation: Long): String? = GoRankingHistoryReceipt.read(
        com.github.kr328.clash.core.BuildConfig.CORE_ENGINE,
        Looper.myLooper() == Looper.getMainLooper(), profile, generation,
        ::nativeReadGoRankingHistoryCombined,
    )
    @Keep
    private external fun nativeReadGoRankingHistoryCombined(profile: ByteArray, generation: Long): ByteArray?
    external fun nativeNotifyDnsChanged(dnsList: String, resetConnections: Boolean)
    external fun nativeSetNodeProbeNetwork(callback: NodeProbeNetwork)
    external fun nativeClearNodeProbeNetwork()
    external fun nativeNotifyNetworkChanged()
    external fun nativeNotifyTimeZoneChanged(name: String, offset: Int)
    external fun nativeNotifyInstalledAppChanged(uidList: String)
    external fun nativeStartTun(fd: Int, stack: String, gateway: String, portal: String, dns: String, cb: TunInterface): Int
    external fun nativeStopTun()
    external fun nativeStartHttp(listenAt: String): String?
    external fun nativeStopHttp()
    external fun nativeQueryGroupNames(excludeNotSelectable: Boolean): String
    external fun nativeQueryGroup(name: String, sort: String): String?
    external fun nativeQueryProxyGroupSelections(parent: String, namesJson: String): String
    external fun nativeQuerySelectedHomeProxy(group: String): String?
    external fun nativeHealthCheck(completable: CompletableDeferred<Unit>, name: String)
    external fun nativeRetestNode(completable: CompletableDeferred<Unit>, name: String, id: String, combined: Boolean)
    external fun nativeHealthCheckAll()
    external fun nativePatchSelector(selector: String, name: String): Boolean
    external fun nativeFetchAndValid(
        completable: FetchCallback,
        path: String,
        url: String,
        force: Boolean
    )

    external fun nativeLoad(completable: CompletableDeferred<Unit>, path: String)
    external fun nativeLoadPurposeRoutes(completable: CompletableDeferred<Unit>, path: String, policy: String)
    external fun nativeQueryPurposeRoutes(): String
    external fun nativeQueryHomeRegionNames(path: String): String
    external fun nativeQueryNodeShare(path: String, group: String, id: String): String
    external fun nativeQueryRustNodeShare(path: String, group: String, name: String, profileDigest: String): String
    external fun nativeExportRustNodeShare(path: String, group: String, name: String, profileDigest: String, rowDigest: String): String
    external fun nativeExportNodeShare(path: String, group: String, id: String, ticket: String): String
    external fun nativeQueryProviders(): String
    external fun nativeUpdateProvider(
        completable: CompletableDeferred<Unit>,
        type: String,
        name: String
    )

    external fun nativeReadOverride(slot: Int): String
    external fun nativeWriteOverride(slot: Int, content: String)
    external fun nativeClearOverride(slot: Int)
    external fun nativeQueryConfiguration(): String
    external fun nativeClearNetworkDiagnostics()
    external fun nativeSubscribeLogcat(callback: LogcatInterface)
    external fun nativeCoreVersion(): String

    // Private in-process wire containing a staged runtime document. Do not
    // return this from an IPC/service API or include it in logs and exceptions.
    private external fun nativePrepareRustLocalPolicyBytes(path: ByteArray, request: ByteArray): ByteArray?

    fun nativePrepareRustLocalPolicy(path: String, policyJson: String): String? {
        if (com.github.kr328.clash.core.BuildConfig.CORE_ENGINE != "rust" ||
            android.os.Looper.myLooper() == android.os.Looper.getMainLooper()) return null
        if (path.length > 4096 || policyJson.length > 384 * 1024) return null
        val pathBytes = path.toByteArray(Charsets.UTF_8)
        val requestBytes = policyJson.toByteArray(Charsets.UTF_8)
        try {
            if (pathBytes.isEmpty() || pathBytes.size > 4096 ||
                requestBytes.isEmpty() || requestBytes.size > 384 * 1024) return null
            val response = nativePrepareRustLocalPolicyBytes(pathBytes, requestBytes) ?: return null
            try {
                if (response.size > 16 * 1024 * 1024) return null
                return Charsets.UTF_8.newDecoder()
                    .decode(java.nio.ByteBuffer.wrap(response)).toString()
            } catch (_: java.nio.charset.CharacterCodingException) {
                return null
            } finally {
                response.fill(0)
            }
        } finally {
            pathBytes.fill(0)
            requestBytes.fill(0)
        }
    }

    external fun nativeRustProfileCheck(path: String): String
    private external fun nativeInitImportOnly(home: String, versionName: String)

    private external fun nativeInit(home: String, versionName: String, sdkVersion: Int)

    init {
        System.loadLibrary("bridge")

        val ctx = Global.application

        if (com.github.kr328.clash.core.BuildConfig.CORE_ENGINE != "rust") {
            ParcelFileDescriptor.open(File(ctx.packageCodePath), ParcelFileDescriptor.MODE_READ_ONLY)
                .detachFd()
        }

        val home = ctx.filesDir.resolve("clash").apply { mkdirs() }.absolutePath
        val versionName = ctx.packageManager.getPackageInfo(ctx.packageName, 0).versionName ?: "unknown"
        val sdkVersion = Build.VERSION.SDK_INT

        Log.d("Home = $home")

        if (com.github.kr328.clash.core.BuildConfig.CORE_ENGINE == "rust")
            nativeInitImportOnly(home, versionName)
        else nativeInit(home, versionName, sdkVersion)
    }
}