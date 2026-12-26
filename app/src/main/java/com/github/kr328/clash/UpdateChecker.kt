package com.github.kr328.clash

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import android.os.Build
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.github.kr328.clash.common.log.Log
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import java.io.File
import java.net.URI
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.R as DesignR

object UpdateChecker {
    private const val GITHUB_REPO = "ojbkxc/ClashMetaForAndroid"
    private const val GITHUB_API_CDN = "https://cdn.lxseek.com/https://api.github.com/repos/$GITHUB_REPO/releases"
    private const val GITHUB_API_DIRECT = "https://api.github.com/repos/$GITHUB_REPO/releases"
    private const val GITHUB_RELEASE_PAGE_PREFIX = "https://github.com/$GITHUB_REPO/releases/tag/"
    private const val PREF_NAME = "update_checker"
    private const val KEY_SKIPPED_VERSION = "skipped_version"

    private val ALLOWED_DOWNLOAD_HOSTS = setOf(
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
        "cdn.lxseek.com",
    )
    private val ALLOWED_CDN_PREFIXES = listOf(
        "/https://github.com/$GITHUB_REPO/",
        "/https://objects.githubusercontent.com/",
        "/https://release-assets.githubusercontent.com/",
    )
    private val SHA256_HEX_REGEX = Regex("""\b([a-fA-F0-9]{64})\b""")

    private val client = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .build()

    private val downloadClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    data class ReleaseInfo(
        val tagName: String,
        val apkDownloadUrl: String,
        val body: String,
        val isPreRelease: Boolean = false,
        val apkFileName: String = "",
        val sha256DownloadUrl: String? = null,
        val htmlUrl: String = "",
    )

    internal fun isAllowedDownloadUrl(url: String): Boolean {
        return try {
            val uri = URI(url)
            if (!uri.scheme.equals("https", ignoreCase = true)) return false
            val host = uri.host?.lowercase() ?: return false
            if (host !in ALLOWED_DOWNLOAD_HOSTS) return false
            if (host == "cdn.lxseek.com") {
                val rawPath = uri.rawPath.orEmpty()
                ALLOWED_CDN_PREFIXES.any { rawPath.startsWith(it) }
            } else {
                true
            }
        } catch (_: Exception) {
            false
        }
    }

    suspend fun checkForUpdate(context: Context): ReleaseInfo? = withContext(Dispatchers.IO) {
        checkForUpdateInternal(GITHUB_API_CDN) ?: checkForUpdateInternal(GITHUB_API_DIRECT)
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

        val release = checkForUpdate(activity)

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

    private fun selectBestApkAsset(assets: JSONArray): Triple<String, String, String?> {
        val apks = mutableListOf<Pair<String, String>>()
        val checksums = mutableMapOf<String, String>()
        for (j in 0 until assets.length()) {
            val asset = assets.getJSONObject(j)
            val name = asset.optString("name", "")
            val url = asset.optString("browser_download_url", "")
            if (name.isBlank() || url.isBlank() || !isAllowedDownloadUrl(url)) continue
            when {
                name.endsWith(".apk", ignoreCase = true) -> apks.add(name to url)
                name.endsWith(".apk.sha256", ignoreCase = true) -> checksums[name] = url
            }
        }
        if (apks.isEmpty()) return Triple("", "", null)

        // Prefer matching device ABI, then universal, then first available APK.
        val chosen = Build.SUPPORTED_ABIS.firstNotNullOfOrNull { abi ->
            apks.firstOrNull { (name, _) -> name.contains(abi, ignoreCase = true) }
        } ?: apks.firstOrNull { (name, _) -> name.contains("universal", ignoreCase = true) }
            ?: apks.first()

        val shaUrl = checksums["${chosen.first}.sha256"]
        return Triple(chosen.first, chosen.second, shaUrl)
    }

    private fun checkForUpdateInternal(apiUrl: String): ReleaseInfo? {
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

            var latestPreRelease: ReleaseInfo? = null
            var latestStableRelease: ReleaseInfo? = null

            for (i in 0 until releasesArray.length()) {
                val json = releasesArray.getJSONObject(i)
                val tagName = json.optString("tag_name", "")
                val body = json.optString("body", "")
                val isPreRelease = json.optBoolean("prerelease", false)
                val htmlUrl = json.optString("html_url", "")

                val assets = json.optJSONArray("assets") ?: continue
                val (apkName, apkUrl, sha256Url) = selectBestApkAsset(assets)
                if (tagName.isBlank() || apkUrl.isBlank()) continue

                val release = ReleaseInfo(
                    tagName = tagName,
                    apkDownloadUrl = apkUrl,
                    body = body,
                    isPreRelease = isPreRelease,
                    apkFileName = apkName,
                    sha256DownloadUrl = sha256Url,
                    htmlUrl = htmlUrl,
                )

                if (isPreRelease) {
                    if (latestPreRelease == null) {
                        latestPreRelease = release
                    }
                } else {
                    if (latestStableRelease == null) {
                        latestStableRelease = release
                    }
                }

                if (latestPreRelease != null && latestStableRelease != null) {
                    break
                }
            }

            when {
                latestPreRelease == null -> latestStableRelease
                latestStableRelease == null -> latestPreRelease
                compareVersions(latestPreRelease.tagName, latestStableRelease.tagName) > 0 -> latestPreRelease
                else -> latestStableRelease
            }
        } catch (e: Exception) {
            Log.w("UpdateChecker error ($apiUrl): ${e.message}")
            null
        }
    }

    fun showUpdateDialog(context: Context, currentVersion: String, release: ReleaseInfo) {
        val needUpdate = compareVersions(currentVersion, release.tagName) < 0
        val typeLabel = if (release.isPreRelease) {
            context.getString(DesignR.string.update_type_prerelease)
        } else {
            ""
        }
        val message = if (needUpdate) {
            context.getString(
                DesignR.string.update_dialog_message,
                currentVersion,
                typeLabel,
                release.tagName,
                release.body.take(240),
            )
        } else {
            context.getString(DesignR.string.already_latest_version, currentVersion)
        }

        val titleRes = if (needUpdate) {
            if (release.isPreRelease) DesignR.string.new_prerelease_found else DesignR.string.new_version_found
        } else {
            DesignR.string.check_update
        }

        val builder = MaterialAlertDialogBuilder(context)
            .setTitle(titleRes)
            .setMessage(message)
            .setPositiveButton(if (needUpdate) DesignR.string.download_update else DesignR.string.btn_ok) { _, _ ->
                if (needUpdate) {
                    handleDownloadClick(context, release)
                }
            }

        if (needUpdate) {
            builder.setNegativeButton(DesignR.string.btn_cancel, null)
            builder.setNeutralButton(DesignR.string.skip_version) { _, _ ->
                skipVersion(context, release.tagName)
            }
        }

        builder.show()
    }

    private fun handleDownloadClick(context: Context, release: ReleaseInfo) {
        val sha256Url = release.sha256DownloadUrl
        if (!isAllowedDownloadUrl(release.apkDownloadUrl)) {
            MaterialAlertDialogBuilder(context)
                .setTitle(DesignR.string.check_update)
                .setMessage(DesignR.string.update_untrusted_url)
                .setPositiveButton(DesignR.string.btn_ok, null)
                .show()
            return
        }

        if (sha256Url != null && isAllowedDownloadUrl(sha256Url) && context is AppCompatActivity) {
            downloadVerifyAndInstall(context, release, sha256Url)
            return
        }

        // Release lacks a SHA-256 checksum asset (e.g. legacy release): send user to the official GitHub page.
        val releasePageUrl = "$GITHUB_RELEASE_PAGE_PREFIX${release.tagName}"
        MaterialAlertDialogBuilder(context)
            .setTitle(DesignR.string.check_update)
            .setMessage(DesignR.string.update_no_checksum_warning)
            .setNegativeButton(DesignR.string.btn_cancel, null)
            .setPositiveButton(DesignR.string.update_open_github_release) { _, _ ->
                runCatching {
                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(releasePageUrl)))
                }
            }
            .show()
    }

    private fun downloadVerifyAndInstall(
        activity: AppCompatActivity,
        release: ReleaseInfo,
        sha256Url: String,
    ) {
        activity.lifecycleScope.launch {
            val progressDialog = withContext(Dispatchers.Main) {
                if (activity.isFinishing || activity.isDestroyed) return@withContext null
                MaterialAlertDialogBuilder(activity)
                    .setTitle(DesignR.string.check_update)
                    .setMessage(DesignR.string.update_downloading_verifying)
                    .setCancelable(false)
                    .show()
            } ?: return@launch

            val verifyResult = withContext(Dispatchers.IO) {
                runCatching {
                    val expectedHash = fetchExpectedSha256(sha256Url)
                        ?: throw IllegalStateException("Invalid SHA-256 checksum file")

                    val updatesDir = File(activity.cacheDir, "updates").apply {
                        if (exists()) {
                            listFiles()?.forEach { it.delete() }
                        } else {
                            mkdirs()
                        }
                    }
                    val safeName = release.apkFileName
                        .substringAfterLast('/')
                        .substringAfterLast('\\')
                        .ifBlank { "update-${release.tagName}.apk" }
                    val apkFile = File(updatesDir, safeName)

                    val actualHash = downloadAndHashFile(release.apkDownloadUrl, apkFile)
                    if (!actualHash.equals(expectedHash, ignoreCase = true)) {
                        apkFile.delete()
                        throw SecurityException("SHA-256 mismatch")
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
    }

    private fun fetchExpectedSha256(url: String): String? {
        val req = Request.Builder().url(url).get().build()
        return downloadClient.newCall(req).execute().use { response ->
            if (!response.isSuccessful) return null
            val text = response.body?.string().orEmpty()
            SHA256_HEX_REGEX.find(text)?.groupValues?.get(1)?.lowercase()
        }
    }

    private fun downloadAndHashFile(url: String, target: File): String {
        val req = Request.Builder().url(url).get().build()
        val digest = MessageDigest.getInstance("SHA-256")
        downloadClient.newCall(req).execute().use { response ->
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

    fun isSkipped(context: Context, tagName: String): Boolean {
        return getPrefs(context).getString(KEY_SKIPPED_VERSION, null) == tagName
    }

    private fun skipVersion(context: Context, tagName: String) {
        getPrefs(context).edit().putString(KEY_SKIPPED_VERSION, tagName).apply()
    }

    private fun getPrefs(context: Context): SharedPreferences {
        return context.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
    }

    fun compareVersions(v1: String, v2: String): Int {
        val version1 = extractVersionNumber(v1)
        val version2 = extractVersionNumber(v2)

        val parts1 = version1.split(".").map { it.toIntOrNull() ?: 0 }
        val parts2 = version2.split(".").map { it.toIntOrNull() ?: 0 }

        for (i in 0 until maxOf(parts1.size, parts2.size)) {
            val p1 = if (i < parts1.size) parts1[i] else 0
            val p2 = if (i < parts2.size) parts2[i] else 0
            if (p1 != p2) return p1.compareTo(p2)
        }
        return 0
    }

    private fun extractVersionNumber(version: String): String {
        val match = Regex("""\d+(?:\.\d+)+""").find(version)
        return match?.value ?: version.trimStart('v', 'V')
    }
}
