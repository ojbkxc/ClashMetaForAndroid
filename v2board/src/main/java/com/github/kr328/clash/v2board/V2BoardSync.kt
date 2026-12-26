package com.github.kr328.clash.v2board

import android.content.Context
import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.net.Proxy
import java.util.concurrent.TimeUnit

class V2BoardSync(private val context: Context) {
    val config = V2BoardConfig(context)
    val session = V2BoardSession(context)

    companion object {
        @Volatile
        private var instance: V2BoardSync? = null

        fun getInstance(context: Context): V2BoardSync {
            return instance ?: synchronized(this) {
                instance ?: V2BoardSync(context.applicationContext).also { instance = it }
            }
        }
    }

    private val httpClient by lazy {
        OkHttpClient.Builder()
            .connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(15, TimeUnit.SECONDS)
            .writeTimeout(15, TimeUnit.SECONDS)
            .callTimeout(25, TimeUnit.SECONDS)
            .followSslRedirects(false)
            .proxy(Proxy.NO_PROXY)
            .build()
    }

    fun isConfiguredServer(value: String): Boolean {
        val normalized = ensureProtocol(value)
        if (!normalized.startsWith("https://")) return false
        return (ConfigManager.getDomains() + ConfigManager.getServerUrl()).any {
            ensureProtocol(it).equals(normalized, ignoreCase = true)
        }
    }

    fun getActiveUrl(): String {
        if (isConfiguredServer(config.serverUrl)) return ensureProtocol(config.serverUrl)
        val primaryUrl = ConfigManager.getServerUrl()
        if (primaryUrl.isNotBlank()) return ensureProtocol(primaryUrl)
        val domain = config.getDomainList().firstOrNull()?.takeIf { it.isNotBlank() } ?: return ""
        return ensureProtocol(domain)
    }

    private fun ensureProtocol(url: String): String {
        val trimmed = url.trim().trimEnd('/')
        if (trimmed.isBlank()) return ""
        if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) {
            return trimmed
        }
        return "https://$trimmed"
    }

    fun resetApi() {}

    suspend fun findWorkingDomain(excludeUrl: String? = null): String? {
        return withContext(Dispatchers.IO) {
            val normalizedExclude = excludeUrl?.let { ensureProtocol(it) }
            for (domain in config.getDomainList()) {
                currentCoroutineContext().ensureActive()
                val url = ensureProtocol(domain)
                if (url.isBlank() || url == normalizedExclude) continue
                try {
                    val request = Request.Builder()
                        .url("$url/api/v1/guest/comm/config")
                        .build()
                    httpClient.newCall(request).execute().use { response ->
                        if (response.isSuccessful) {
                            config.serverUrl = url
                            Log.d("V2BoardSync: Found working domain")
                            return@withContext url
                        }
                    }
                } catch (_: java.io.IOException) {} catch (_: IllegalArgumentException) {}
            }
            null
        }
    }

    private fun executeAuthedGet(baseUrl: String, path: String, cleanAuth: String): Pair<Int, String> {
        // Only send credentials via Authorization header (supported by V2Board User middleware);
        // avoid query-string auth_data so tokens are not recorded in server/proxy access logs.
        val headerReq = Request.Builder()
            .url("$baseUrl$path")
            .header("Accept", "application/json")
            .header("Authorization", cleanAuth)
            .get()
            .build()

        return httpClient.newCall(headerReq).execute().use { response ->
            response.code to (response.body?.string() ?: "")
        }
    }

    private suspend fun executeAuthedGetWithFailover(path: String, cleanAuth: String): Pair<String, Pair<Int, String>> {
        var currentUrl = getActiveUrl()
        if (currentUrl.isBlank()) {
            currentUrl = findWorkingDomain()
                ?: throw IllegalStateException("No working server URL found")
        }

        // Try the backup once. Do not retry the backup inside the primary request's catch.
        val result = try {
            executeAuthedGet(currentUrl, path, cleanAuth)
        } catch (failure: java.io.IOException) {
            currentCoroutineContext().ensureActive()
            val backup = findWorkingDomain(currentUrl) ?: throw failure
            SyncLog.add("主域名连接失败，已切换至备用域名")
            return backup to executeAuthedGet(backup, path, cleanAuth)
        }
        if (result.first in 500..599) {
            val backup = findWorkingDomain(currentUrl) ?: return currentUrl to result
            SyncLog.add("主域名异常 (HTTP ${result.first})，已切换至备用域名")
            return backup to executeAuthedGet(backup, path, cleanAuth)
        }
        return currentUrl to result
    }

    suspend fun fetchSubscribeUrl(): Result<String> {
        return withContext(Dispatchers.IO) {
            try {
                val auth = session.authData
                if (auth.isBlank()) {
                    SyncLog.add("获取订阅失败: 未登录")
                    return@withContext Result.failure(Exception("Not logged in"))
                }

                val cleanAuth = auth.trim().removeSurrounding("\"").removeSurrounding("'")
                val initialUrl = getActiveUrl()
                if (initialUrl.isNotBlank()) {
                    SyncLog.add("后端地址: ${SyncLog.maskUrl(initialUrl)}")
                    SyncLog.add("请求订阅信息: ${SyncLog.maskUrl(initialUrl)}/api/v1/user/getSubscribe")
                } else {
                    SyncLog.add("正在探测可用域名...")
                }

                val (activeUrl, result) = executeAuthedGetWithFailover("/api/v1/user/getSubscribe", cleanAuth)
                val (code, responseBody) = result

                SyncLog.add("服务器响应: HTTP $code")

                if (code in 200..299) {
                    val json = JSONObject(responseBody)
                    val data = json.optJSONObject("data")

                    if (data != null) {
                        currentCoroutineContext().ensureActive()
                        if (!session.updateSubscription(auth, data)) {
                            return@withContext Result.failure(IllegalStateException("Account changed"))
                        }
                        val subscribeUrl = if (data.isNull("subscribe_url")) "" else data.optString("subscribe_url").trim()
                        val token = if (data.isNull("token")) "" else data.optString("token").trim()

                        val finalUrl = when {
                            subscribeUrl.isNotBlank() -> subscribeUrl
                            token.isNotBlank() -> "$activeUrl/api/v1/client/subscribe?token=$token"
                            else -> null
                        }

                        SyncLog.add("最终订阅URL: ${finalUrl?.let { SyncLog.maskUrl(it) }}")

                        if (finalUrl != null) {
                            if (finalUrl.startsWith("http://") || finalUrl.startsWith("https://")) {
                                Result.success(finalUrl)
                            } else {
                                SyncLog.add("错误: 订阅URL格式无效")
                                Result.failure(Exception("Invalid subscribe URL format"))
                            }
                        } else {
                            SyncLog.add("错误: 服务器未返回订阅地址")
                            Result.failure(Exception("Subscribe URL is empty"))
                        }
                    } else {
                        val msg = json.optString("message", "Unknown error")
                        SyncLog.add("服务器返回异常: $msg")
                        Result.failure(Exception(msg))
                    }
                } else {
                    Log.w("V2BoardSync: HTTP error: $code")

                    if (code == 401 || code == 403) {
                        SyncLog.add("请求被拒绝 (HTTP $code)，可能需要重新登录")
                        Result.failure(Exception("HTTP $code，可能需要重新登录"))
                    } else {
                        try {
                            val json = JSONObject(responseBody)
                            val msg = json.optString("message", "HTTP $code")
                            SyncLog.add("请求失败: $msg")
                            Result.failure(Exception(msg))
                        } catch (_: Exception) {
                            SyncLog.add("请求失败: HTTP $code")
                            Result.failure(Exception("HTTP $code"))
                        }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                Log.w("V2BoardSync: Network error", e)
                SyncLog.add("网络错误: ${e.message}")
                Result.failure(e)
            }
        }
    }

    suspend fun fetchUserInfo(): Result<Unit> {
        return withContext(Dispatchers.IO) {
            try {
                val auth = session.authData
                if (auth.isBlank()) return@withContext Result.failure(Exception("Not logged in"))

                val cleanAuth = auth.trim().removeSurrounding("\"").removeSurrounding("'")
                val (_, result) = executeAuthedGetWithFailover("/api/v1/user/info", cleanAuth)
                val (code, responseBody) = result

                if (code in 200..299) {
                    val json = JSONObject(responseBody)
                    val data = json.optJSONObject("data")
                    if (data != null) {
                        currentCoroutineContext().ensureActive()
                        if (!session.updateBalance(auth, data.optInt("balance", 0))) {
                            return@withContext Result.failure(IllegalStateException("Account changed"))
                        }
                    }
                    Result.success(Unit)
                } else {
                    Result.failure(Exception("HTTP $code"))
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                Log.w("V2BoardSync: fetchUserInfo error", e)
                Result.failure(e)
            }
        }
    }
}
