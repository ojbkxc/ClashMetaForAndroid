package com.github.kr328.clash

import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import android.os.Build
import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import java.util.concurrent.TimeUnit

object UpdateChecker {
    private const val GITHUB_API_CDN = "https://cdn.lxseek.com/https://api.github.com/repos/ojbkxc/ClashMetaForAndroid/releases"
    private const val GITHUB_API_DIRECT = "https://api.github.com/repos/ojbkxc/ClashMetaForAndroid/releases"
    private const val PREF_NAME = "update_checker"
    private const val KEY_SKIPPED_VERSION = "skipped_version"

    private val client = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(10, TimeUnit.SECONDS)
        .build()

    data class ReleaseInfo(
        val tagName: String,
        val apkDownloadUrl: String,
        val body: String,
        val isPreRelease: Boolean = false
    )

    suspend fun checkForUpdate(context: Context): ReleaseInfo? = withContext(Dispatchers.IO) {
        // 先尝试 CDN 地址，失败则降级到直接地址
        checkForUpdateInternal(GITHUB_API_CDN) ?: checkForUpdateInternal(GITHUB_API_DIRECT)
    }

    private fun selectBestApkUrl(assets: JSONArray): String {
        val apks = mutableListOf<Pair<String, String>>()
        for (j in 0 until assets.length()) {
            val asset = assets.getJSONObject(j)
            val name = asset.optString("name", "")
            val url = asset.optString("browser_download_url", "")
            if (name.endsWith(".apk", ignoreCase = true) && url.isNotBlank()) {
                apks.add(name to url)
            }
        }
        if (apks.isEmpty()) return ""

        // Prefer matching device ABI, then universal, then first available APK.
        for (abi in Build.SUPPORTED_ABIS) {
            apks.firstOrNull { (name, _) -> name.contains(abi, ignoreCase = true) }
                ?.let { return it.second }
        }
        apks.firstOrNull { (name, _) -> name.contains("universal", ignoreCase = true) }
            ?.let { return it.second }
        return apks.first().second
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

                val assets = json.optJSONArray("assets") ?: continue
                val apkUrl = selectBestApkUrl(assets)
                if (tagName.isBlank() || apkUrl.isBlank()) continue

                val release = ReleaseInfo(tagName, apkUrl, body, isPreRelease)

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
        val versionTypeLabel = if (release.isPreRelease) "【测试版】" else ""
        val message = if (needUpdate) {
            "当前版本: $currentVersion\n${versionTypeLabel}最新版本: ${release.tagName}\n\n更新内容:\n${release.body.take(200)}"
        } else {
            "当前已是最新版本 ($currentVersion)"
        }

        val title = if (needUpdate) {
            if (release.isPreRelease) "发现测试版本" else "发现新版本"
        } else {
            "已是最新"
        }

        val builder = AlertDialog.Builder(context)
            .setTitle(title)
            .setMessage(message)
            .setPositiveButton(if (needUpdate) "下载更新" else "确定") { _, _ ->
                if (needUpdate) {
                    val intent = Intent(Intent.ACTION_VIEW, Uri.parse(release.apkDownloadUrl))
                    context.startActivity(intent)
                }
            }
            .setNegativeButton("取消", null)

        if (needUpdate) {
            builder.setNeutralButton("跳过此版本") { _, _ ->
                skipVersion(context, release.tagName)
            }
        }

        builder.show()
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

    // 版本比较: "1.2.3" > "1.2.2", "Prerelease-alpha-2.0.1" > "2.0.0"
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

    // 从版本字符串中提取语义版本号，兼容 "v2.0.2", "v2.0.2-alpha", "Prerelease-alpha-2.0.1" 等格式
    private fun extractVersionNumber(version: String): String {
        val match = Regex("""\d+(?:\.\d+)+""").find(version)
        return match?.value ?: version.trimStart('v', 'V')
    }
}
