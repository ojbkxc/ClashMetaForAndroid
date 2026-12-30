package com.github.kr328.clash.core.bridge

import android.os.Looper
import android.system.Os
import android.system.OsConstants
import android.system.StructStat
import com.github.kr328.clash.common.Global
import io.github.madeye.meow.core.MeowCore
import kotlinx.coroutines.CompletableDeferred
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File
import java.io.FileInputStream
import java.nio.ByteBuffer
import java.util.UUID

/** Only the service's private processing directory may be written. Installed profiles are read-only. */
internal object PureProfiles {
    const val MAX = 8 * 1024 * 1024
    const val LOCAL = 1
    const val FETCHED = 2
    const val RUNTIME = 3
    const val HOME = 4
    const val QUERY = 5
    const val EXPORT = 6
    const val POLICY = 7
    const val HEADERS = 8
    const val LOCAL_FRAMED = 9
    const val FETCHED_FRAMED = 10

    fun primary(path: String, staging: Boolean): File {
        check(Looper.myLooper() != Looper.getMainLooper())
        val root = Global.application.filesDir.canonicalFile
        val dir = File(path)
        require(dir.isAbsolute && dir.isDirectory)
        val expected = if (dir.name == "processing") root.resolve("processing") else {
            require(!staging && UUID.fromString(dir.name).toString() == dir.name)
            root.resolve("imported").resolve(dir.name)
        }
        require(dir.canonicalFile == expected)
        return expected.resolve("config.yaml")
    }

    private fun StructStat.matches(other: StructStat): Boolean =
        st_dev == other.st_dev && st_ino == other.st_ino && st_size == other.st_size &&
            st_mtime == other.st_mtime && other.st_nlink == 1L

    fun read(file: File): ByteArray {
        val before = Os.lstat(file.path)
        require(OsConstants.S_ISREG(before.st_mode) && before.st_nlink == 1L && before.st_size in 1..MAX.toLong())
        return FileInputStream(file).use { input ->
            require(before.matches(Os.fstat(input.fd)))
            val data = ProfilePayload.read(input, before.st_size)
            if (!before.matches(Os.fstat(input.fd)) || !before.matches(Os.lstat(file.path))) {
                data.fill(0)
                error("subscription:storage")
            }
            data
        }
    }

    fun call(op: Int, bytes: ByteArray, json: String = ""): ByteArray? {
        require(json.length <= 384 * 1024)
        val request = json.toByteArray()
        return try {
            require(request.size <= 384 * 1024)
            MeowCore.nativeProfile(op, bytes, request)
        } finally {
            request.fill(0)
        }
    }

    fun text(op: Int, source: ByteArray, json: String = ""): String? {
        val response = try { call(op, source, json) } finally { source.fill(0) } ?: return null
        return try {
            Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(response)).toString()
        } finally {
            response.fill(0)
        }
    }

    fun project(path: String, op: Int, json: String = ""): String? = try {
        text(op, read(primary(path, false)), json)
    } catch (_: Exception) {
        null
    }
}

/** Build-time counterpart of the legacy bridge. No JNI or dynamic loader in this class. */
@Suppress("UNUSED_PARAMETER")
object Bridge {
    fun nativeRustProfileCheck(path: String): String =
        PureProfiles.project(path, PureProfiles.RUNTIME) ?: "format"

    fun nativeQueryHomeRegionNames(path: String): String =
        PureProfiles.project(path, PureProfiles.HOME).orEmpty()

    fun nativeQueryRustNodeShare(path: String, group: String, name: String, profileDigest: String): String =
        PureProfiles.project(path, PureProfiles.QUERY, Json.encodeToString(listOf(group, name, profileDigest))).orEmpty()

    fun nativeExportRustNodeShare(path: String, group: String, name: String, profileDigest: String, rowDigest: String): String =
        PureProfiles.project(path, PureProfiles.EXPORT, Json.encodeToString(listOf(group, name, profileDigest, rowDigest))).orEmpty()

    fun nativePrepareRustLocalPolicy(path: String, policyJson: String): String? =
        PureProfiles.project(path, PureProfiles.POLICY, policyJson)

    fun nativeFetchAndValid(completable: FetchCallback, path: String, url: String, force: Boolean) =
        PureTransfer.fetch(completable, path, url, force)

    // Common dispatch code also references these Go-only signatures. Abort
    // immediately on a dispatch regression, even in an unoptimized debug APK.
    private fun unavailable(): Nothing = error("Go operation unavailable in Rust-only APK")
    internal fun nativeActiveConnectionSnapshot(): String? = unavailable()
    internal fun nativeGoRankingHistoryCombined(profile: String, generation: Long): String? = unavailable()
    fun nativeReset(): Unit = unavailable()
    fun nativeForceGc(): Unit = unavailable()
    fun nativeSuspend(suspend: Boolean): Unit = unavailable()
    fun nativeQueryTunnelState(): String = unavailable()
    fun nativeQueryTrafficNow(): Long = unavailable()
    fun nativeQueryTrafficTotal(): Long = unavailable()
    fun nativeActiveTrafficSnapshot(): String = unavailable()
    fun nativeNotifyDnsChanged(dnsList: String, resetConnections: Boolean): Unit = unavailable()
    fun nativeSetNodeProbeNetwork(callback: NodeProbeNetwork): Unit = unavailable()
    fun nativeClearNodeProbeNetwork(): Unit = unavailable()
    fun nativeNotifyNetworkChanged(): Unit = unavailable()
    fun nativeNotifyTimeZoneChanged(name: String, offset: Int): Unit = unavailable()
    fun nativeNotifyInstalledAppChanged(uidList: String): Unit = unavailable()
    fun nativeStartTun(fd: Int, stack: String, gateway: String, portal: String, dns: String, cb: TunInterface): Int = unavailable()
    fun nativeStopTun(): Unit = unavailable()
    fun nativeStartHttp(listenAt: String): String? = unavailable()
    fun nativeStopHttp(): Unit = unavailable()
    fun nativeQueryGroupNames(excludeNotSelectable: Boolean): String = unavailable()
    fun nativeQueryGroup(name: String, sort: String): String? = unavailable()
    fun nativeQueryProxyGroupSelections(parent: String, namesJson: String): String = unavailable()
    fun nativeQuerySelectedHomeProxy(group: String): String? = unavailable()
    fun nativeHealthCheck(completable: CompletableDeferred<Unit>, name: String): Unit = unavailable()
    fun nativeRetestNode(completable: CompletableDeferred<Unit>, name: String, id: String, combined: Boolean): Unit = unavailable()
    fun nativeHealthCheckAll(): Unit = unavailable()
    fun nativePatchSelector(selector: String, name: String): Boolean = unavailable()
    fun nativeLoad(completable: CompletableDeferred<Unit>, path: String): Unit = unavailable()
    fun nativeLoadPurposeRoutes(completable: CompletableDeferred<Unit>, path: String, policy: String): Unit = unavailable()
    fun nativeQueryPurposeRoutes(): String = unavailable()
    fun nativeQueryNodeShare(path: String, group: String, id: String): String = unavailable()
    fun nativeExportNodeShare(path: String, group: String, id: String, ticket: String): String = unavailable()
    fun nativeQueryProviders(): String = unavailable()
    fun nativeUpdateProvider(completable: CompletableDeferred<Unit>, type: String, name: String): Unit = unavailable()
    fun nativeReadOverride(slot: Int): String = unavailable()
    fun nativeWriteOverride(slot: Int, content: String): Unit = unavailable()
    fun nativeClearOverride(slot: Int): Unit = unavailable()
    fun nativeQueryConfiguration(): String = unavailable()
    fun nativeClearNetworkDiagnostics(): Unit = unavailable()
    fun nativeSubscribeLogcat(callback: LogcatInterface): Unit = unavailable()
    fun nativeCoreVersion(): String = unavailable()
}
