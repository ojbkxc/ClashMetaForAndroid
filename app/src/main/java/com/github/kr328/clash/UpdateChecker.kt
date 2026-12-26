package com.github.kr328.clash

import android.content.Context
import android.content.Intent
import android.content.DialogInterface
import android.content.pm.PackageManager
import android.os.Build
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.github.kr328.clash.common.compat.versionCodeCompat
import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.json.JSONArray
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.R as DesignR

internal object UpdateChecker {
    private const val GITHUB_REPO = ReleasePolicy.REPOSITORY
    private const val GITHUB_API_CDN = "https://cdn.lxseek.com/https://api.github.com/repos/$GITHUB_REPO/releases"
    private const val GITHUB_API_DIRECT = "https://api.github.com/repos/$GITHUB_REPO/releases"
    private val checkLock = Mutex()
    private val installLock = Mutex()
    private var cached: ReleasePolicy.Release? = null
    private var lastCheck = 0L
    private val SHA256_HEX_REGEX = Regex("""\b([a-fA-F0-9]{64})\b""")

    private val client = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .callTimeout(20, TimeUnit.SECONDS)
        .followSslRedirects(false)
        .build()

    private val downloadClient = client.newBuilder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .callTimeout(5, TimeUnit.MINUTES)
        .followRedirects(false)
        .build()

    suspend fun checkForUpdate(context: Context, manual: Boolean = false): ReleasePolicy.Release? =
        withContext(Dispatchers.IO) {
            if (context.packageName != "com.lxseek.alpha" || "arm64-v8a" !in Build.SUPPORTED_ABIS) {
                return@withContext null
            }
            val started = android.os.SystemClock.elapsedRealtime()
            checkLock.withLock {
                if (cached != null && (lastCheck >= started || (!manual && started - lastCheck < 300_000L))) {
                    return@withLock cached
                }
                val release = checkForUpdateInternal(GITHUB_API_DIRECT) ?: checkForUpdateInternal(GITHUB_API_CDN)
                if (release != null) {
                    cached = release
                    lastCheck = android.os.SystemClock.elapsedRealtime()
                }
                release
            }
        }

    suspend fun checkAndPrompt(activity: AppCompatActivity) {
        val currentVersion = try {
            activity.packageManager.getPackageInfo(activity.packageName, 0).versionName ?: "unknown"
        } catch (_: Exception) {
            "unknown"
        }

        val progressDialog = withContext(Dispatchers.Main) {
            if (activity.isFinishing || activity.isDestroyed) return@withContext null
            MaterialAlertDialogBuilder(activity)
                .setTitle(DesignR.string.check_update)
                .setMessage(DesignR.string.checking_update)
                .setCancelable(false)
                .show()
        } ?: return

        val release = checkForUpdate(activity, manual = true)

        withContext(Dispatchers.Main) {
            if (progressDialog.isShowing) {
                progressDialog.dismiss()
            }
            if (activity.isFinishing || activity.isDestroyed) return@withContext

            if (release == null) {
                MaterialAlertDialogBuilder(activity)
                    .setTitle(DesignR.string.check_update)
                    .setMessage(DesignR.string.check_update_failed)
                    .setPositiveButton(DesignR.string.btn_ok, null)
                    .show()
                return@withContext
            }

            showUpdateDialog(activity, currentVersion, release)
        }
    }

    private fun checkForUpdateInternal(apiUrl: String): ReleasePolicy.Release? {
        return try {
            val request = Request.Builder()
                .url(apiUrl)
                .header("Accept", "application/vnd.github.v3+json")
                .build()
            val releasesArray = client.newCall(request).execute().use { response ->
                if (!response.isSuccessful) return null
                val body = response.body?.string() ?: return null
                JSONArray(body)
            }

            var latest: ReleasePolicy.Release? = null
            for (i in 0 until releasesArray.length()) {
                val json = releasesArray.optJSONObject(i) ?: continue
                if (json.optBoolean("draft") || json.optBoolean("prerelease")) continue
                val tag = json.optString("tag_name")
                val assets = json.optJSONArray("assets") ?: continue
                val urls = (0 until assets.length()).mapNotNull {
                    assets.optJSONObject(it)?.optString("browser_download_url")
                }
                val candidate = ReleasePolicy.parse(tag, json.optString("body"), urls) ?: continue
                if (latest == null || ReleasePolicy.compare(candidate.tag, latest.tag) > 0) latest = candidate
            }
            latest
        } catch (e: Exception) {
            Log.w("UpdateChecker error ($apiUrl): ${e.message}")
            null
        }
    }

    fun showUpdateDialog(context: AppCompatActivity, currentVersion: String, release: ReleasePolicy.Release) {
        val needUpdate = release.isNewerThan(currentVersion, BuildConfig.VERSION_CODE)
        val message = if (needUpdate) {
            context.getString(
                DesignR.string.update_dialog_message,
                currentVersion,
                "",
                release.tag,
                context.getString(DesignR.string.home_required_update),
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
            builder.setPositiveButton(DesignR.string.btn_ok, null).show()
            return
        }

        // Keep the prompt underneath the installer, including after cancellation or failure.
        val dialog = builder.setCancelable(false)
            .setPositiveButton(DesignR.string.download_update, null)
            .setNegativeButton(DesignR.string.home_exit_update) { _, _ -> context.finishAffinity() }
            .show()
        dialog.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener {
            downloadVerifyAndInstall(context, release)
        }
    }

    private fun downloadVerifyAndInstall(activity: AppCompatActivity, release: ReleasePolicy.Release) {
        activity.lifecycleScope.launch {
            if (!installLock.tryLock()) return@launch
            try {
                installUpdate(activity, release)
            } finally {
                installLock.unlock()
            }
        }
    }

    private suspend fun installUpdate(activity: AppCompatActivity, release: ReleasePolicy.Release) {
        val progressDialog = withContext(Dispatchers.Main) {
            if (activity.isFinishing || activity.isDestroyed) return@withContext null
            MaterialAlertDialogBuilder(activity)
                .setTitle(DesignR.string.check_update)
                .setMessage(DesignR.string.update_downloading_verifying)
                .setCancelable(false)
                .show()
        } ?: return

        val verifyResult = withContext(Dispatchers.IO) {
            runCatching {
                val expectedHash = fetchExpectedSha256(release.url + ".sha256")
                    ?: throw IllegalStateException("Invalid SHA-256 checksum file")

                val updatesDir = File(activity.cacheDir, "updates").apply {
                    if (exists()) {
                        listFiles()?.forEach { it.delete() }
                    } else {
                        mkdirs()
                    }
                }
                val apkFile = File(updatesDir, release.name)
                val actualHash = try {
                    downloadAndHashFile(release.url, apkFile)
                } catch (error: Exception) {
                    apkFile.delete()
                    throw error
                }
                if (!actualHash.equals(expectedHash, ignoreCase = true)) {
                    apkFile.delete()
                    throw SecurityException("SHA-256 mismatch")
                }
                @Suppress("DEPRECATION")
                val installed = activity.packageManager.getPackageInfo(activity.packageName, PackageManager.GET_SIGNATURES)
                @Suppress("DEPRECATION")
                val candidate = activity.packageManager.getPackageArchiveInfo(apkFile.path, PackageManager.GET_SIGNATURES)
                @Suppress("DEPRECATION")
                if (candidate == null || candidate.packageName != installed.packageName ||
                    candidate.versionCodeCompat <= installed.versionCodeCompat ||
                    (release.code != null && candidate.versionCodeCompat != release.code.toLong()) ||
                    ReleasePolicy.compare(candidate.versionName.orEmpty(), release.tag) != 0 ||
                    candidate.signatures.isNullOrEmpty() ||
                    !candidate.signatures.contentEquals(installed.signatures)
                ) {
                    apkFile.delete()
                    throw SecurityException("Incompatible update")
                }
                apkFile
            }
        }

        withContext(Dispatchers.Main) {
            if (progressDialog.isShowing) {
                progressDialog.dismiss()
            }
            if (activity.isFinishing || activity.isDestroyed) return@withContext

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
                } catch (e: Exception) {
                    Log.w("UpdateChecker install error: ${e.message}")
                    MaterialAlertDialogBuilder(activity)
                        .setTitle(DesignR.string.check_update)
                        .setMessage(activity.getString(DesignR.string.update_download_failed, e.message ?: "unknown"))
                        .setPositiveButton(DesignR.string.btn_ok, null)
                        .show()
                }
            } else {
                val err = verifyResult.exceptionOrNull()
                val msg = if (err is SecurityException) {
                    activity.getString(DesignR.string.update_checksum_mismatch)
                } else {
                    activity.getString(DesignR.string.update_download_failed, err?.message ?: "unknown")
                }
                MaterialAlertDialogBuilder(activity)
                    .setTitle(DesignR.string.check_update)
                    .setMessage(msg)
                    .setPositiveButton(DesignR.string.btn_ok, null)
                    .show()
            }
        }
    }

    // Follow only HTTPS redirects to GitHub's release storage.
    private fun openAsset(url: String): Response {
        var request = Request.Builder().url(url).build()
        repeat(5) {
            val response = downloadClient.newCall(request).execute()
            if (!response.isRedirect) return response
            val next = response.use { it.header("Location")?.let(request.url::resolve) }
            if (next == null || !next.isHttps || next.port != 443 ||
                next.host !in setOf("github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com")) {
                throw SecurityException("Unexpected download redirect")
            }
            request = request.newBuilder().url(next).build()
        }
        throw IllegalStateException("Too many download redirects")
    }

    private fun fetchExpectedSha256(url: String): String? {
        return openAsset(url).use { response ->
            if (!response.isSuccessful) return null
            val text = response.peekBody(4096L).string()
            SHA256_HEX_REGEX.find(text)?.groupValues?.get(1)?.lowercase()
        }
    }

    private fun downloadAndHashFile(url: String, target: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        openAsset(url).use { response ->
            if (!response.isSuccessful) {
                throw IllegalStateException("HTTP ${response.code}")
            }
            val body = response.body ?: throw IllegalStateException("Empty body")
            body.byteStream().use { input ->
                target.outputStream().use { output ->
                    val buffer = ByteArray(16 * 1024)
                    while (true) {
                        val read = input.read(buffer)
                        if (read <= 0) break
                        digest.update(buffer, 0, read)
                        output.write(buffer, 0, read)
                    }
                }
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }
}
