package com.github.kr328.clash.v2board

import android.content.Context
import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.net.Proxy
import java.net.URLEncoder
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
            // 禁用代理，防止抓包工具拦截
            .proxy(Proxy.NO_PROXY)
            .build()
    }

    fun getActiveUrl(): String {
        if (config.serverUrl.isNotBlank()) return ensureProtocol(config.serverUrl)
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
                } catch (_: Exception) {}
            }
            null
        }
    }

    private fun executeAuthedGet(baseUrl: String, path: String, cleanAuth: String): Pair<Int, String> {
        val headerReq = Request.Builder()
            .url("$baseUrl$path")
            .header("Accept", "application/json")
            .header("Authorization", cleanAuth)
            .get()
            .build()

        val (headerCode, headerBody) = httpClient.newCall(headerReq).execute().use { response ->
            response.code to (response.body?.string() ?: "")
        }
        if (headerCode != 401 && headerCode != 403) {
            return headerCode to headerBody
        }

        // Fallback for backends/proxies that strip Authorization and require query auth_data
        val separator = if (path.contains('?')) '&' else '?'
        val queryReq = Request.Builder()
            .url("$baseUrl$path${separator}auth_data=${URLEncoder.encode(cleanAuth, "UTF-8")}")
            .header("Accept", "application/json")
            .get()
            .build()

        return httpClient.newCall(queryReq).execute().use { response ->
            response.code to (response.body?.string() ?: "")
        }
    }

    private suspend fun executeAuthedGetWithFailover(path: String, cleanAuth: String): Pair<String, Pair<Int, String>> {
        var currentUrl = getActiveUrl()
        if (currentUrl.isBlank()) {
            currentUrl = findWorkingDomain()
                ?: throw IllegalStateException("No working server URL found")
        }

        return try {
            val result = executeAuthedGet(currentUrl, path, cleanAuth)
            if (result.first in 500..599) {
                val backupUrl = findWorkingDomain(excludeUrl = currentUrl)
                if (backupUrl != null) {
                    SyncLog.add("主域名异常 (HTTP ${result.first})，已切换到备用域名: ${SyncLog.maskUrl(backupUrl)}")
                    return backupUrl to executeAuthedGet(backupUrl, path, cleanAuth)
                }
            }
            currentUrl to result
        } catch (primaryErr: Exception) {
            val backupUrl = findWorkingDomain(excludeUrl = currentUrl)
            if (backupUrl != null) {
                SyncLog.add("主域名连接失败，已切换到备用域名: ${SyncLog.maskUrl(backupUrl)}")
                backupUrl to executeAuthedGet(backupUrl, path, cleanAuth)
            } else {
                throw primaryErr
            }
        }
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
                        val plan = data.optJSONObject("plan")
                        session.planName = plan?.optString("name", "") ?: ""
                        session.resetDay = data.optInt("reset_day", 0)
                        if (data.has("expired_at") && !data.isNull("expired_at")) {
                            session.expiredAt = data.optLong("expired_at", 0L) * 1000L
                        }

                        val email = data.optString("email", "")
                        if (email.isNotBlank()) {
                            session.email = email
                            Log.d("V2BoardSync: got email: $email")
                        }

                        val subscribeUrl = data.optString("subscribe_url", "")
                        val token = data.optString("token", "")

                        Log.d("V2BoardSync: got subscribe_url, token present: ${token.isNotBlank()}, plan: ${session.planName}")
                        SyncLog.add("获取到订阅地址")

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
                        session.balance = data.optInt("balance", 0)
                        Log.d("V2BoardSync: balance=${session.balance}")
                    }
                    Result.success(Unit)
                } else {
                    Result.failure(Exception("HTTP $code"))
                }
            } catch (e: Exception) {
                Log.w("V2BoardSync: fetchUserInfo error", e)
                Result.failure(e)
            }
        }
    }
}
