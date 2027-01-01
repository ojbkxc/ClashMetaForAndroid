package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.content.Context
import android.content.Intent
import android.content.DialogInterface
import android.content.pm.PackageManager
import android.os.Build
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import com.github.kr328.clash.common.compat.versionCodeCompat
import com.github.kr328.clash.util.apkContainsOnlyMeow
import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.json.JSONArray
import java.io.File
import java.util.zip.ZipFile
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.R as DesignR

internal object UpdateChecker {
    private const val GITHUB_REPO = ReleasePolicy.REPOSITORY
    private const val GITHUB_API_CDN = "https://cdn.lxseek.com/https://api.github.com/repos/$GITHUB_REPO/releases"
    private const val GITHUB_API_DIRECT = "https://api.github.com/repos/$GITHUB_REPO/releases"
    private const val GITHUB_API_LATEST = "$GITHUB_API_DIRECT/latest"
    private val engine = ReleasePolicy.Engine.fromId(BuildConfig.CORE_ENGINE)
    private val checkLock = Mutex()
    private val installLock = Mutex()
    // Rust has one cold-foreground user connection per process, independent of update metadata.
    // Go retains its existing update bootstrap behavior.
    private val startupConnectionClaim = StartupConnectionClaim(allowed = engine != null)
    @Volatile private var gate = StartupUpdateGate()
    private data class Prompt(
        val activity: java.lang.ref.WeakReference<AppCompatActivity>,
        val dialog: java.lang.ref.WeakReference<androidx.appcompat.app.AlertDialog>,
        val release: ReleasePolicy.Release,
        val connectionReady: Boolean,
    )
    private var activePrompt: Prompt? = null
    private const val MAX_CHECKSUM_BYTES = 4096L
    private const val MAX_APK_BYTES = 256L * 1024 * 1024

    private val client = OkHttpClient.Builder()
        .connectTimeout(5, TimeUnit.SECONDS)
        .readTimeout(5, TimeUnit.SECONDS)
        .callTimeout(6, TimeUnit.SECONDS)
        .followSslRedirects(false)
        .build()

    private val downloadClient = client.newBuilder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .callTimeout(5, TimeUnit.MINUTES)
        .followRedirects(false)
        .build()

    private fun supported(context: Context): Boolean =
        engine != null && context.packageName == "com.lxseek.alpha" && "arm64-v8a" in Build.SUPPORTED_ABIS

    // Keep the existing Go update bootstrap separate from normal Rust cold launch.
    fun claimStartupConnection(context: Context): Boolean {
        if (!supported(context) || engine != ReleasePolicy.Engine.GO) return false
        return gate.needsStartupConnection(android.os.SystemClock.elapsedRealtime(),
            BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE) && startupConnectionClaim.claim()
    }

    fun claimRustColdConnection(context: Context, profileReady: Boolean,
        foreground: Boolean, alreadyConnected: Boolean): Boolean =
        supported(context) && engine == ReleasePolicy.Engine.RUST &&
            startupConnectionClaim.claimCold(profileReady, foreground, alreadyConnected)

    fun canClaimStartupConnection(): Boolean = startupConnectionClaim.available()

    fun canDispatchStartupConnection(): Boolean = startupConnectionClaim.canDispatch()

    fun suppressStartupConnection() {
        startupConnectionClaim.suppress()
    }

    suspend fun checkForUpdate(
        context: Context, manual: Boolean = false,
        retryFailedMetadata: Boolean = false, pathRetryReason: Int? = null,
    ): ReleasePolicy.Release? = withContext(Dispatchers.IO) {
            if (!supported(context)) {
                return@withContext null
            }
            val started = android.os.SystemClock.elapsedRealtime()
            checkLock.withLock {
                val snapshot = gate
                if (snapshot.reuseMetadata(android.os.SystemClock.elapsedRealtime(), started, manual, retryFailedMetadata)) {
                    if (retryFailedMetadata) gate = snapshot.reconsiderDeferredOnReadyPath()
                    return@withLock snapshot.release
                }
                // Log a coalesced path retry only if it actually starts an
                // HTTP lookup; cache reuse is not a fresh network request.
                if (pathRetryReason != null) D.record(D.Source.UPDATE, D.Event.UPDATE_PATH_RETRY,
                    detail = pathRetryReason)
                D.record(D.Source.UPDATE, D.Event.UPDATE_CHECK)
                val primary = checkForUpdateInternal(GITHUB_API_LATEST, D.Event.UPDATE_PRIMARY_HTTP, single = true)
                // A pre-response transport failure affects the same origin's list path
                // too. Do not burn a second TLS timeout before a different-origin fallback.
                val release = primary.release
                    ?: (if (primary.transportFailure) null else checkForUpdateInternal(
                        GITHUB_API_DIRECT, D.Event.UPDATE_LIST_HTTP).release)
                    ?: checkForUpdateInternal(GITHUB_API_CDN, D.Event.UPDATE_BACKUP_HTTP).release
                kotlinx.coroutines.currentCoroutineContext().ensureActive()
                gate = snapshot.checked(android.os.SystemClock.elapsedRealtime(), release)
                D.record(D.Source.UPDATE, D.Event.UPDATE_CHECK_RESULT, detail = if (release == null) 0 else 1)
                D.record(D.Source.UPDATE, D.Event.UPDATE_INSTALLED_BUILD, detail = BuildConfig.VERSION_CODE)
                if (release != null) {
                    D.recordReleaseTarget(release.tag, release.code)
                    val decision = when {
                        !release.isNewerThan(BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE) -> 0
                        gate.deferredRelease == release -> 2
                        else -> 1
                    }
                    D.record(D.Source.UPDATE, D.Event.UPDATE_DECISION, detail = decision)
                } else D.record(D.Source.UPDATE, D.Event.UPDATE_DECISION, detail = 3)
                release
            }
        }

    fun foregroundCheckDue(connected: Boolean, checkedWithVpn: Boolean, nextAttempt: Long): Boolean =
        gate.foregroundCheckDue(android.os.SystemClock.elapsedRealtime(), connected, checkedWithVpn, nextAttempt)

    // Shortcut/tile callers only use the fast path after a recent check. A known
    // newer release or an unknown state must be handled by the visible activity.
    fun allowBackgroundStart(): Boolean = gate.allowBackgroundStart(
        android.os.SystemClock.elapsedRealtime(), BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE,
    )

    fun requiresUpdate(release: ReleasePolicy.Release): Boolean =
        gate.requiresUpdateFor(release, BuildConfig.VERSION_NAME, BuildConfig.VERSION_CODE)

    suspend fun checkAndPrompt(activity: AppCompatActivity) {
        val currentVersion = try {
            activity.packageManager.getPackageInfo(activity.packageName, 0).versionName ?: "unknown"
        } catch (_: Exception) {
            "unknown"
        }

        val progressDialog = withContext(Dispatchers.Main) {
            if (activity.isFinishing || activity.isDestroyed) return@withContext null
            showWhileVisible(activity) {
                MaterialAlertDialogBuilder(activity)
                    .setTitle(DesignR.string.check_update)
                    .setMessage(DesignR.string.checking_update)
                    .setCancelable(false)
            }
        } ?: return

        val release = try {
            checkForUpdate(activity, manual = true)
        } finally {
            withContext(NonCancellable + Dispatchers.Main) {
                if (progressDialog.isShowing) progressDialog.dismiss()
            }
        }

        withContext(Dispatchers.Main) {
            if (!visible(activity)) return@withContext

            if (release == null) {
                showWhileVisible(activity) {
                    MaterialAlertDialogBuilder(activity)
                        .setTitle(DesignR.string.check_update)
                        .setMessage(DesignR.string.check_update_failed)
                        .setPositiveButton(DesignR.string.btn_ok, null)
                }
                return@withContext
            }

            showUpdateDialog(activity, currentVersion, release)
        }
    }

    private data class MetadataAttempt(val release: ReleasePolicy.Release?, val transportFailure: Boolean = false)

    private suspend fun checkForUpdateInternal(apiUrl: String, event: D.Event, single: Boolean = false): MetadataAttempt {
        var responseSeen = false
        return try {
            val request = Request.Builder()
                .url(apiUrl)
                .header("Accept", "application/vnd.github.v3+json")
                .header("Cache-Control", "no-cache")
                .build()
            val releasesArray = executeUpdateHttp(client, request) { response ->
                responseSeen = true
                D.record(D.Source.UPDATE, event,
                    if (response.isSuccessful) D.Level.INFO else D.Level.WARNING, response.code)
                if (!response.isSuccessful) return@executeUpdateHttp null
                val body = response.peekBody(2L * 1024 * 1024 + 1)
                if (body.contentLength() > 2L * 1024 * 1024) return@executeUpdateHttp null
                if (single) JSONArray().put(org.json.JSONObject(body.string())) else JSONArray(body.string())
            } ?: return MetadataAttempt(null)

            var latest: ReleasePolicy.Release? = null
            for (i in 0 until releasesArray.length()) {
                val json = releasesArray.optJSONObject(i) ?: continue
                if (json.optBoolean("draft") || json.optBoolean("prerelease")) continue
                val tag = json.optString("tag_name")
                val assets = json.optJSONArray("assets") ?: continue
                val urls = (0 until assets.length()).mapNotNull {
                    assets.optJSONObject(it)?.optString("browser_download_url")
                }
                val candidate = ReleasePolicy.parse(tag, json.optString("body"), urls, engine ?: continue, BuildConfig.PURE_RUST) ?: continue
                if (latest == null || ReleasePolicy.compare(candidate.tag, latest.tag) > 0) latest = candidate
            }
            MetadataAttempt(latest)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (e: Exception) {
            // No private URL, payload, or exception message in diagnostics.
            D.record(D.Source.UPDATE, event, D.Level.WARNING, 0)
            D.recordUpdateException(e, D.Event.UPDATE_CHECK_FAILED)
            val transport = MetadataTransportFailure.code(e)
            if (transport != null) D.record(D.Source.UPDATE, D.Event.UPDATE_TRANSPORT_FAILURE,
                D.Level.WARNING, transport)
            Log.w("UpdateChecker error: ${e.javaClass.simpleName}")
            MetadataAttempt(null, MetadataTransportFailure.skipSameOrigin(responseSeen, e))
        }
    }

    /** The activity can leave its visible window between an update check and the dialog show.
     * A rejected window must not crash the app or clear the mandatory-update state. */
    private fun visible(activity: AppCompatActivity): Boolean =
        !activity.isFinishing && !activity.isDestroyed &&
            activity.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)

    // The factory MUST be lazy: even constructing MaterialAlertDialogBuilder
    // can use Android window/theme state. Dispatch before the factory runs.
    private suspend fun showWhileVisible(activity: AppCompatActivity,
        builder: () -> MaterialAlertDialogBuilder): androidx.appcompat.app.AlertDialog? =
        withContext(Dispatchers.Main.immediate) {
            if (!visible(activity)) return@withContext null
            try {
                builder().show()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                D.recordUpdateException(error, D.Event.UPDATE_DIALOG_FAILED)
                null
            }
        }

    suspend fun showUpdateDialog(
        context: AppCompatActivity, currentVersion: String, release: ReleasePolicy.Release,
        connectionReady: Boolean = true,
        onExit: () -> Unit = { context.finishAffinity() },
    ): Unit = withContext(Dispatchers.Main.immediate) {
        try {
            showUpdateDialogOnMain(context, currentVersion, release, connectionReady, onExit)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            D.recordUpdateException(error, D.Event.UPDATE_DIALOG_FAILED)
        }
    }

    // All access to activePrompt and its lifecycle observers is on main.
    private suspend fun showUpdateDialogOnMain(
        context: AppCompatActivity, currentVersion: String, release: ReleasePolicy.Release,
        connectionReady: Boolean, onExit: () -> Unit,
    ) {
        // A concurrent lookup can replace the metadata while the caller awaits
        // service readiness or dispatches to the main thread.
        if (!visible(context) || gate.release != release) return
        val needUpdate = release.isNewerThan(currentVersion, BuildConfig.VERSION_CODE)
        val message = if (needUpdate) {
            context.getString(
                if (connectionReady) DesignR.string.update_required_versions else DesignR.string.update_available_versions,
                "$currentVersion (${BuildConfig.VERSION_CODE})",
                release.code?.let { "${release.tag} ($it)" } ?: release.tag,
            )
        } else {
            context.getString(DesignR.string.already_latest_version, currentVersion)
        }

        val titleRes = if (needUpdate) {
            DesignR.string.new_version_found
        } else {
            DesignR.string.check_update
        }

        val builder = MaterialAlertDialogBuilder(context)
            .setTitle(titleRes)
            .setMessage(message)

        if (!needUpdate) {
            showWhileVisible(context) { builder.setPositiveButton(DesignR.string.btn_ok, null) }
            return
        }

        // Startup and explicit Connect can complete the same metadata lookup together.
        // Only one mandatory dialog may be active in the process at a time.
        val previousPrompt = activePrompt
        if (previousPrompt != null && previousPrompt.activity.get() === context &&
            previousPrompt.dialog.get()?.isShowing == true &&
            shouldKeepUpdatePrompt(previousPrompt.release, release,
                previousPrompt.connectionReady, connectionReady, installLock.isLocked)) return
        // An offline prompt offered "continue current"; a newly ready VPN
        // must upgrade it to the mandatory prompt, without interrupting an
        // installation already in progress.
        // A recreated or different owner must never be blocked by the old window.
        previousPrompt?.dialog?.get()?.dismiss()
        // Keep the prompt underneath the installer, including after cancellation or failure.
        val dialog = showWhileVisible(context) {
            builder.setCancelable(false)
                .setPositiveButton(DesignR.string.download_update, null)
                .setNegativeButton(if (connectionReady) DesignR.string.home_exit_update else DesignR.string.update_continue_current) { _, _ ->
                    if (connectionReady) {
                        try { onExit() } catch (error: Exception) {
                            D.recordUpdateException(error, D.Event.UPDATE_DIALOG_FAILED)
                        }
                    } else gate = gate.deferAfterInstallerFailure(release)
                }
        } ?: return
        val prompt = Prompt(java.lang.ref.WeakReference(context), java.lang.ref.WeakReference(dialog), release, connectionReady)
        activePrompt = prompt
        D.record(D.Source.UPDATE, D.Event.UPDATE_DIALOG_SHOWN)
        val destroyObserver = object : DefaultLifecycleObserver {
            override fun onDestroy(owner: LifecycleOwner) {
                if (activePrompt === prompt) activePrompt = null
                if (dialog.isShowing) dialog.dismiss()
            }
        }
        dialog.setOnDismissListener {
            context.lifecycle.removeObserver(destroyObserver)
            if (activePrompt === prompt) activePrompt = null
        }
        context.lifecycle.addObserver(destroyObserver)
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            downloadVerifyAndInstall(context, release) {
                gate = gate.deferAfterInstallerFailure(release)
                dialog.dismiss()
            }
        }
    }

    private fun downloadVerifyAndInstall(
        activity: AppCompatActivity, release: ReleasePolicy.Release, dismissGate: () -> Unit,
    ) {
        activity.lifecycleScope.launch(Dispatchers.Main.immediate) {
            if (!installLock.tryLock()) return@launch
            try {
                installUpdate(activity, release, dismissGate)
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                D.recordUpdateException(error, D.Event.UPDATE_DOWNLOAD_FAILED)
                // Preserve the update gate; recovery is only offered on a valid visible window.
                showRecovery(activity, release, DesignR.string.update_unavailable, dismissGate)
            } finally {
                installLock.unlock()
            }
        }
    }

    private suspend fun installUpdate(
        activity: AppCompatActivity, release: ReleasePolicy.Release, dismissGate: () -> Unit,
    ) {
        val progressDialog = withContext(Dispatchers.Main) {
            if (activity.isFinishing || activity.isDestroyed) return@withContext null
            showWhileVisible(activity) {
                MaterialAlertDialogBuilder(activity)
                    .setTitle(DesignR.string.check_update)
                    .setMessage(DesignR.string.update_downloading_verifying)
                    .setCancelable(false)
            }
        } ?: return

        // Every attempt owns a distinct directory. Cancelling an old socket must
        // not race a retry or delete the APK Android's installer may still be reading.
        var attemptDir: File? = null
        var dispatched = false
        try {
            val verifyResult: Result<File> = try {
                Result.success(withContext(Dispatchers.IO) {
                    val expectedHash = fetchExpectedSha256(release)
                        ?: throw SecurityException("Invalid or unavailable SHA-256 sidecar")
                    val updatesDir = File(activity.cacheDir, "updates").apply {
                        if (!isDirectory && !mkdirs()) throw java.io.IOException("Update cache unavailable")
                    }
                    pruneOldAttempts(updatesDir)
                    val dir = File(updatesDir, "attempt-${java.util.UUID.randomUUID()}")
                    if (!dir.mkdir()) throw java.io.IOException("Update attempt unavailable")
                    attemptDir = dir
                    val apkFile = File(dir, release.name)
                    val actualHash = downloadAndHashFile(release.url, apkFile)
                    ensureActive()
                    if (!actualHash.equals(expectedHash, ignoreCase = true)) {
                        throw SecurityException("SHA-256 mismatch")
                    }
                    @Suppress("DEPRECATION")
                    val installed = activity.packageManager.getPackageInfo(activity.packageName, PackageManager.GET_SIGNATURES)
                    @Suppress("DEPRECATION")
                    val candidate = activity.packageManager.getPackageArchiveInfo(apkFile.path,
                        PackageManager.GET_SIGNATURES or PackageManager.GET_META_DATA)
                    @Suppress("DEPRECATION")
                    if (candidate == null || candidate.packageName != installed.packageName ||
                        !release.matchesArchive(candidate.versionName, candidate.versionCodeCompat, installed.versionCodeCompat) ||
                        candidate.signatures.isNullOrEmpty() ||
                        !candidate.signatures.contentEquals(installed.signatures)
                    ) {
                        throw SecurityException("Incompatible update")
                    }
                    val archiveId = candidate.applicationInfo?.metaData?.get(ReleasePolicy.ENGINE_METADATA)
                    val packaging = candidate.applicationInfo?.metaData?.get(ReleasePolicy.PACKAGING_METADATA)?.toString()
                    val matches = if (BuildConfig.PURE_RUST) {
                        ReleasePolicy.matchesPureEngine(engine, archiveId?.toString(), packaging,
                            apkContainsOnlyMeow(listOf(apkFile), Build.SUPPORTED_ABIS.asList()))
                    } else packaging != "rust-pure" && ZipFile(apkFile).use { zip ->
                        fun has(name: String) = zip.getEntry("lib/arm64-v8a/$name")?.let {
                            !it.isDirectory && it.size > 0
                        } == true
                        ReleasePolicy.matchesEngine(engine ?: throw SecurityException("Unknown engine"),
                            archiveId?.toString(), candidate.versionCodeCompat,
                            has("libbridge.so") && has("libclash.so"), has("libmeow_android_ffi.so"))
                    }
                    if (!matches) throw SecurityException("Incompatible update engine")
                    apkFile
                })
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                D.recordUpdateException(error, if (error is SecurityException)
                    D.Event.UPDATE_VERIFY_FAILED else D.Event.UPDATE_DOWNLOAD_FAILED)
                Result.failure(error)
            }

            withContext(Dispatchers.Main) {
                if (progressDialog.isShowing) progressDialog.dismiss()
                // Do not launch an installer over another app or a destroyed window.
                // The prompt remains available for a deliberate retry on return.
                if (!visible(activity) ||
                    !activity.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) return@withContext

                val apkFile = verifyResult.getOrNull()
                if (apkFile != null) {
                    try {
                        val contentUri = FileProvider.getUriForFile(
                            activity,
                            "${activity.packageName}.update.fileprovider",
                            apkFile,
                        )
                        val installIntent = Intent(Intent.ACTION_VIEW).apply {
                            setDataAndType(contentUri, "application/vnd.android.package-archive")
                            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                        }
                        activity.startActivity(installIntent)
                        dispatched = true
                        D.record(D.Source.UPDATE, D.Event.UPDATE_INSTALL)
                    } catch (e: Exception) {
                        D.recordUpdateException(e, D.Event.UPDATE_INSTALL_FAILED)
                        Log.w("UpdateChecker install error: ${e.javaClass.simpleName}")
                        showRecovery(activity, release, DesignR.string.update_installer_unavailable, dismissGate)
                    }
                } else {
                    val err = verifyResult.exceptionOrNull()
                    Log.w("Update package unavailable: ${err?.javaClass?.simpleName}")
                    showRecovery(
                        activity, release,
                        if (err is SecurityException) DesignR.string.update_unverified
                        else DesignR.string.update_unavailable,
                        dismissGate,
                    )
                }
            }
        } finally {
            withContext(NonCancellable + Dispatchers.Main) {
                if (progressDialog.isShowing) progressDialog.dismiss()
            }
            if (!dispatched) withContext(NonCancellable + Dispatchers.IO) {
                attemptDir?.deleteRecursively()
            }
        }
    }

    private fun pruneOldAttempts(updatesDir: File) {
        // Recently handed-off files are left intact for Android's installer.
        // Old downloads are disposable cache files, not user data.
        val cutoff = System.currentTimeMillis() - TimeUnit.DAYS.toMillis(1)
        updatesDir.listFiles()?.forEach { file ->
            val modified = file.lastModified()
            if (modified > 0L && modified < cutoff &&
                (file.name.startsWith("attempt-") || (file.isFile && file.name.endsWith(".apk")))) {
                file.deleteRecursively()
            }
        }
    }

    // Release metadata alone cannot lock a user out when there is no usable installer.
    // Continuing dismisses only this check, not future ones.
    private suspend fun showRecovery(
        activity: AppCompatActivity, release: ReleasePolicy.Release, message: Int, dismissGate: () -> Unit,
    ) {
        showWhileVisible(activity) {
            MaterialAlertDialogBuilder(activity)
                .setTitle(DesignR.string.check_update)
                .setMessage(message)
                .setPositiveButton(DesignR.string.retry) { _, _ -> downloadVerifyAndInstall(activity, release, dismissGate) }
                .setNegativeButton(DesignR.string.update_continue_current) { _, _ -> dismissGate() }
        }
    }

    private sealed interface AssetResult<out T> {
        data class Redirect(val location: okhttp3.HttpUrl?) : AssetResult<Nothing>
        data class Complete<T>(val value: T) : AssetResult<T>
    }

    // Follow only HTTPS redirects to GitHub's release storage. No live body or
    // response leaves the callback, so cancellation aborts the streaming download.
    private suspend fun <T> readAsset(url: String, consume: (Response) -> T): T {
        var request = Request.Builder().url(url).build()
        repeat(5) {
            val current = request
            val result: AssetResult<T> = executeUpdateHttp(downloadClient, current) { response ->
                if (response.isRedirect)
                    AssetResult.Redirect(response.header("Location")?.let(current.url::resolve))
                else AssetResult.Complete(consume(response))
            }
            when (result) {
                is AssetResult.Complete -> return result.value
                is AssetResult.Redirect -> {
                    val next = result.location
                    if (next == null || !next.isHttps || next.port != 443 ||
                        next.host !in setOf("github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com")) {
                        throw SecurityException("Unexpected download redirect")
                    }
                    request = current.newBuilder().url(next).build()
                }
            }
        }
        throw IllegalStateException("Too many download redirects")
    }

    private suspend fun fetchExpectedSha256(release: ReleasePolicy.Release): String? {
        return readAsset(release.url + ".sha256") { response ->
            if (!response.isSuccessful) throw java.io.IOException("HTTP ${response.code}")
            val body = response.peekBody(MAX_CHECKSUM_BYTES + 1)
            if (body.contentLength() > MAX_CHECKSUM_BYTES) return@readAsset null
            ReleasePolicy.checksumFor(body.string(), release.name)
        }
    }

    private suspend fun downloadAndHashFile(url: String, target: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        readAsset(url) { response ->
            if (!response.isSuccessful) {
                throw IllegalStateException("HTTP ${response.code}")
            }
            val body = response.body ?: throw IllegalStateException("Empty body")
            val size = body.contentLength()
            if (size == 0L || size > MAX_APK_BYTES) throw SecurityException("Invalid APK size")
            var total = 0L
            body.byteStream().use { input ->
                target.outputStream().use { output ->
                    val buffer = ByteArray(16 * 1024)
                    while (true) {
                        val read = input.read(buffer)
                        if (read <= 0) break
                        total += read
                        if (total > MAX_APK_BYTES) throw SecurityException("APK size limit exceeded")
                        digest.update(buffer, 0, read)
                        output.write(buffer, 0, read)
                    }
                }
            }
            if (total == 0L || (size >= 0 && size != total)) throw java.io.IOException("Incomplete APK")
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }
}
