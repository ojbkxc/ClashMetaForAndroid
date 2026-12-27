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
            .followRedirects(false)
            .followSslRedirects(false)
            .proxy(Proxy.NO_PROXY)
            .build()
    }

    fun configuredOrigins(): Set<String> =
        (listOf(ConfigManager.getServerUrl()) + ConfigManager.getDomains())
            .mapNotNull(PanelOrigin::configuredBase).toSet()

    fun isConfiguredServer(value: String): Boolean = PanelOrigin.configuredBase(value) in configuredOrigins()
    fun isPanelPage(value: String?): Boolean = PanelOrigin.of(value) in configuredOrigins()

    fun getActiveUrl(): String {
        val origins = configuredOrigins()
        val identity = session.identity()
        if (identity.auth.isNotBlank() && identity.origin in origins) return identity.origin
        return PanelOrigin.configuredBase(config.serverUrl)?.takeIf { it in origins } ?: origins.firstOrNull().orEmpty()
    }

    fun resetApi() {}

    suspend fun findWorkingDomain(excludeUrl: String? = null): String? {
        return withContext(Dispatchers.IO) {
            val normalizedExclude = PanelOrigin.of(excludeUrl)
            for (url in configuredOrigins()) {
                currentCoroutineContext().ensureActive()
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

    private fun safeFailure(e: Exception): String = when {
        e is javax.net.ssl.SSLPeerUnverifiedException || e is javax.net.ssl.SSLHandshakeException -> "subscription:cert"
        e.message == "subscription:http:401" -> "subscription:http:401"
        e.message == "subscription:invalid" || e is org.json.JSONException -> "subscription:invalid"
        else -> "subscription:network"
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
            if (!response.isSuccessful) return@use response.code to ""
            val body = response.body ?: return@use response.code to ""
            val max = 1024L * 1024
            val source = body.source()
            require(body.contentLength() <= max && !source.request(max + 1)) { "subscription:invalid" }
            response.code to source.readUtf8()
        }
    }

    /** A stored value from the page is only a candidate until the issuing panel accepts it. */
    suspend fun verifyLogin(origin: String, candidate: String): Result<Unit> = withContext(Dispatchers.IO) {
        try {
            check(origin in configuredOrigins() && candidate.isNotBlank()) { "subscription:http:401" }
            val (code, response) = executeAuthedGet(origin, "/api/v1/user/info", candidate)
            currentCoroutineContext().ensureActive()
            when {
                code !in 200..299 -> Result.failure(IllegalStateException("subscription:http:$code"))
                JSONObject(response).optJSONObject("data") == null -> Result.failure(IllegalStateException("subscription:invalid"))
                else -> Result.success(Unit)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (e: Exception) {
            Result.failure(IllegalStateException(safeFailure(e)))
        }
    }

    // An authenticated request belongs to its login origin, even when another configured
    // panel is healthy. Do not follow a redirect or transparently copy the Authorization header.
    private fun sessionGet(path: String, identity: SessionIdentity, cleanAuth: String): Pair<String, Pair<Int, String>> {
        val origin = identity.origin
        check(origin in configuredOrigins() && session.isCurrent(identity)) { "subscription:http:401" }
        return origin to executeAuthedGet(origin, path, cleanAuth)
    }

    suspend fun fetchSubscribeUrl(identity: SessionIdentity = session.identity()): Result<String> {
        return withContext(Dispatchers.IO) {
            try {
                val auth = identity.auth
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

                val (activeUrl, result) = sessionGet("/api/v1/user/getSubscribe", identity, cleanAuth)
                val (code, responseBody) = result

                SyncLog.add("服务器响应: HTTP $code")

                if (code in 200..299) {
                    val json = JSONObject(responseBody)
                    val data = json.optJSONObject("data")

                    if (data != null) {
                        currentCoroutineContext().ensureActive()
                        if (!session.updateSubscription(identity, data)) {
                            return@withContext Result.failure(IllegalStateException("Account changed"))
                        }
                        val subscribeUrl = if (data.isNull("subscribe_url")) "" else data.optString("subscribe_url").trim()
                        val token = if (data.isNull("token")) "" else data.optString("token").trim()

                        val finalUrl = when {
                            subscribeUrl.isNotBlank() -> subscribeUrl
                            token.isNotBlank() -> android.net.Uri.parse("$activeUrl/api/v1/client/subscribe").buildUpon().appendQueryParameter("token", token).build().toString()
                            else -> null
                        }

                        SyncLog.add("已读取订阅信息")

                        if (finalUrl != null) {
                            if (PanelOrigin.of(finalUrl) != null) {
                                Result.success(finalUrl)
                            } else {
                                SyncLog.add("错误: 订阅URL格式无效")
                                Result.failure(Exception("subscription:https"))
                            }
                        } else {
                            SyncLog.add("错误: 服务器未返回订阅地址")
                            Result.failure(Exception("Subscribe URL is empty"))
                        }
                    } else {
                        Result.failure(Exception("subscription:invalid"))
                    }
                } else {
                    SyncLog.add("获取订阅失败 (HTTP $code)")
                    Result.failure(Exception("subscription:http:$code"))
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                Log.w("V2BoardSync: Subscription request failed")
                SyncLog.add("获取订阅失败，请检查网络或重新登录")
                Result.failure(IllegalStateException(safeFailure(e)))
            }
        }
    }

    suspend fun fetchUserInfo(identity: SessionIdentity = session.identity()): Result<Unit> {
        return withContext(Dispatchers.IO) {
            try {
                val auth = identity.auth
                if (auth.isBlank()) return@withContext Result.failure(Exception("Not logged in"))

                val cleanAuth = auth.trim().removeSurrounding("\"").removeSurrounding("'")
                val (_, result) = sessionGet("/api/v1/user/info", identity, cleanAuth)
                val (code, responseBody) = result

                if (code in 200..299) {
                    val json = JSONObject(responseBody)
                    val data = json.optJSONObject("data")
                    if (data != null) {
                        currentCoroutineContext().ensureActive()
                        if (!session.updateBalance(identity, data.optInt("balance", 0))) {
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
                Log.w("V2BoardSync: Account request failed")
                Result.failure(IllegalStateException(safeFailure(e)))
            }
        }
    }
}
