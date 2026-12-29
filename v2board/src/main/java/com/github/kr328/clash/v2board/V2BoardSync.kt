package com.github.kr328.clash.v2board

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.content.Context
import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.json.JSONObject
import org.json.JSONTokener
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

    // A password is dispatched only once to its selected HTTPS API. Never
    // redirect, copy cookies, or retry against a different frontend/API pair.
    private val nativeLoginClient by lazy {
        httpClient.newBuilder()
            .retryOnConnectionFailure(false)
            .authenticator(okhttp3.Authenticator.NONE)
            .proxyAuthenticator(okhttp3.Authenticator.NONE)
            .cookieJar(okhttp3.CookieJar.NO_COOKIES)
            .followRedirects(false)
            .followSslRedirects(false)
            .addNetworkInterceptor { chain ->
                val request = chain.request()
                val exchange = request.tag(NativePanelLogin.Exchange::class.java)
                if (exchange == null || !exchange.claim())
                    throw java.io.IOException("Native login exchange already dispatched")
                val allowedPath = (request.method == "POST" && request.url.encodedPath == NativePanelLogin.PATH) ||
                    (request.method == "GET" && request.url.encodedPath == "/api/v1/user/info")
                if (!allowedPath || request.url.query != null || exchange.origin !in configuredOrigins() ||
                    !PanelEndpoints.isBound(exchange.origin, exchange.apiOrigin) ||
                    PanelOrigin.of(request.url.toString()) != exchange.apiOrigin)
                    throw java.io.IOException("panel:browser-required")
                chain.proceed(request)
            }
            .build()
    }

    private val healthClient by lazy {
        httpClient.newBuilder()
            .connectTimeout(4, TimeUnit.SECONDS).readTimeout(4, TimeUnit.SECONDS)
            .callTimeout(5, TimeUnit.SECONDS).retryOnConnectionFailure(false).build()
    }

    fun configuredOrigins(): Set<String> =
        (listOf(ConfigManager.getServerUrl()) + ConfigManager.getDomains())
            .mapNotNull(PanelOrigin::configuredBase).toSet()

    fun isConfiguredServer(value: String): Boolean = PanelOrigin.configuredBase(value) in configuredOrigins()
    fun isPanelPage(value: String?): Boolean = PanelOrigin.of(value) in configuredOrigins()

    fun getActiveUrl(): String {
        val origins = configuredOrigins()
        val identity = session.identity()
        if (session.isCurrent(identity) && identity.origin in origins) return identity.origin
        // Do not reuse the old client's persisted failover address: a historical 200
        // HTML response could have permanently poisoned that value.
        return origins.firstOrNull().orEmpty()
    }

    fun resetApi() {}

    /** Anonymous, bounded pre-login probe. Never persist an origin or send auth here. */
    suspend fun findWorkingDomain(excludeUrl: String? = null): String? {
        val excluded = PanelOrigin.of(excludeUrl)
        val candidates = configuredOrigins().sortedBy { it == excluded }.take(4)
            .mapNotNull { origin -> PanelEndpoints.apiFor(origin)?.let { origin to it } }
        return findHealthyPanel(candidates, healthClient) { readDataObject(it) != null }
    }

    /** Read only a bounded, actual JSON object and its required data object. */
    private fun readDataObject(response: Response): JSONObject? {
        val body = response.body ?: throw IllegalStateException("panel:invalid")
        val max = 1024L * 1024
        val source = body.source()
        require(body.contentLength() <= max && !source.request(max + 1)) { "panel:invalid" }
        val payload = source.readUtf8()
        return when (PanelResponseKind.classify(response.header("Content-Type"), payload)) {
            PanelResponseKind.HtmlPage -> throw IllegalStateException("panel:html")
            PanelResponseKind.Invalid -> throw IllegalStateException("panel:invalid")
            PanelResponseKind.JsonObject -> {
                val json = JSONTokener(payload.trimStart { it.isWhitespace() || it == '\uFEFF' })
                val envelope = json.nextValue() as? JSONObject
                if (json.nextClean() != 0.toChar()) throw IllegalStateException("panel:invalid")
                envelope?.optJSONObject("data")
            }
        } ?: throw IllegalStateException("panel:invalid")
    }

    private fun safeFailure(e: Exception): String = when {
        e is javax.net.ssl.SSLPeerUnverifiedException || e is javax.net.ssl.SSLHandshakeException -> "subscription:cert"
        e.message == "subscription:http:401" -> "subscription:http:401"
        e.message == "Account changed" -> "Account changed"
        e.message == "panel:html" -> "panel:html"
        e.message == "panel:invalid" || e is org.json.JSONException -> "panel:invalid"
        e.message == "subscription:invalid" -> "subscription:invalid"
        else -> "subscription:network"
    }

    private suspend fun executeAuthedGet(baseUrl: String, path: String, cleanAuth: String,
                                         client: OkHttpClient = httpClient, nativeOrigin: String? = null): Pair<Int, JSONObject?> {
        // Only send credentials via Authorization header (supported by V2Board User middleware);
        // avoid query-string auth_data so tokens are not recorded in server/proxy access logs.
        val headerReq = Request.Builder()
            .url("$baseUrl$path")
            .header("Accept", "application/json")
            .header("Authorization", cleanAuth)
            .get()
            .apply {
                if (nativeOrigin != null) {
                    header("Cache-Control", "no-store")
                    tag(NativePanelLogin.Exchange::class.java, NativePanelLogin.Exchange(nativeOrigin, baseUrl))
                }
            }
            .build()

        return executePanelHttp(client, headerReq) { response ->
            if (!response.isSuccessful) return@executePanelHttp response.code to null
            response.code to readDataObject(response)
        }
    }

    /** A stored value from the page is only a candidate until the issuing panel accepts it. */
    suspend fun verifyLogin(origin: String, apiOrigin: String, candidate: String): Result<Unit> =
        verifyLogin(origin, apiOrigin, candidate, expectedEmail = null)

    private suspend fun verifyLogin(origin: String, apiOrigin: String, candidate: String,
                                    expectedEmail: String?): Result<Unit> = withContext(Dispatchers.IO) {
        try {
            check(origin in configuredOrigins() && PanelEndpoints.isBound(origin, apiOrigin) && candidate.isNotBlank()) { "subscription:http:401" }
            val clean = candidate.trim().removeSurrounding("\"").removeSurrounding("'")
            val (code, response) = executeAuthedGet(apiOrigin, "/api/v1/user/info", clean,
                if (expectedEmail == null) httpClient else nativeLoginClient,
                nativeOrigin = origin.takeIf { expectedEmail != null })
            currentCoroutineContext().ensureActive()
            when {
                code !in 200..299 -> Result.failure(IllegalStateException("subscription:http:$code"))
                expectedEmail != null -> {
                    NativePanelLogin.requireAccount(expectedEmail, response?.opt("email"))
                    check(origin in configuredOrigins() && PanelEndpoints.isBound(origin, apiOrigin)) { "panel:browser-required" }
                    Result.success(Unit)
                }
                (response?.opt("email") as? String).isNullOrBlank() &&
                    PanelResponseKind.balance(response?.opt("balance")) == null -> Result.failure(IllegalStateException("panel:invalid"))
                else -> Result.success(Unit)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (e: Exception) {
            Result.failure(IllegalStateException(if (expectedEmail != null) nativeLoginFailure(e) else safeFailure(e)))
        }
    }

    // Standard first-party V2Board endpoint; no persistence or automatic retry.
    // The owner in the UI must fence the verified candidate to its active login
    // operation before saving the new session. Unknown/challenged APIs stay closed.
    suspend fun nativeLogin(origin: String, apiOrigin: String, email: String, password: String): Result<String> =
        withContext(Dispatchers.IO) {
            try {
                val account = NativePanelLogin.email(email)
                val request = NativePanelLogin.request(origin, apiOrigin, configuredOrigins(), account, password)
                val candidate = NativePanelLogin.fetch(nativeLoginClient, request) { response ->
                    readDataObject(response)?.opt("auth_data")
                }
                currentCoroutineContext().ensureActive()
                verifyLogin(origin, apiOrigin, candidate, expectedEmail = account).getOrThrow()
                currentCoroutineContext().ensureActive()
                Result.success(candidate)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                Result.failure(IllegalStateException(nativeLoginFailure(e)))
            }
        }

    private fun nativeLoginFailure(e: Exception): String = when (e.message) {
        "panel:credentials", "panel:browser-required", "panel:rate-limit", "panel:login-rejected",
        "panel:account-mismatch", "panel:invalid", "panel:html", "subscription:cert", "subscription:network" -> e.message!!
        "subscription:http:400", "subscription:http:401", "subscription:http:422" -> "panel:credentials"
        "subscription:http:403", "subscription:http:404", "subscription:http:405" -> "panel:browser-required"
        "subscription:http:429" -> "panel:rate-limit"
        else -> if (e.message?.startsWith("subscription:http:") == true) "panel:login-rejected" else safeFailure(e)
    }

    // Authenticated requests go only to the persisted API paired with the login frontend.
    // Do not follow a redirect or transparently copy the Authorization header to a fallback.
    private suspend fun sessionGet(path: String, identity: SessionIdentity, cleanAuth: String): Pair<String, Pair<Int, JSONObject?>> {
        val origin = identity.origin
        check(origin in configuredOrigins() && session.isCurrent(identity)) { "subscription:http:401" }
        check(session.canRefresh(identity)) { "Account changed" }
        return identity.apiOrigin to executeAuthedGet(identity.apiOrigin, path, cleanAuth)
    }

    suspend fun fetchSubscribeUrl(identity: SessionIdentity = session.identity()): Result<String> {
        D.record(D.Source.SUBSCRIPTION, D.Event.SUBSCRIPTION_REQUEST)
        return withContext(Dispatchers.IO) {
            try {
                val auth = identity.auth
                if (auth.isBlank()) {
                    SyncLog.add("获取订阅失败: 未登录")
                    return@withContext Result.failure(IllegalStateException("panel:not_authenticated"))
                }

                val cleanAuth = auth.trim().removeSurrounding("\"").removeSurrounding("'")
                val initialUrl = identity.apiOrigin.takeIf { session.isCurrent(identity) }.orEmpty()
                if (initialUrl.isNotBlank()) {
                    SyncLog.add("后端地址: ${SyncLog.maskUrl(initialUrl)}")
                    SyncLog.add("请求订阅信息: ${SyncLog.maskUrl(initialUrl)}/api/v1/user/getSubscribe")
                } else {
                    SyncLog.add("正在探测可用域名...")
                }

                val (activeUrl, result) = sessionGet("/api/v1/user/getSubscribe", identity, cleanAuth)
                val (code, data) = result

                SyncLog.add("服务器响应: HTTP $code")
                D.record(D.Source.SUBSCRIPTION, D.Event.PANEL_EVENT, if (code in 200..299) D.Level.INFO else D.Level.WARNING, code)

                if (code in 200..299) {
                    if (data != null) {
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
                                currentCoroutineContext().ensureActive()
                                if (!session.updateSubscription(identity, data)) {
                                    return@withContext Result.failure(IllegalStateException("Account changed"))
                                }
                                Result.success(finalUrl).also { D.record(D.Source.SUBSCRIPTION, D.Event.SUBSCRIPTION_UPDATED) }
                            } else {
                                SyncLog.add("错误: 订阅URL格式无效")
                                Result.failure(Exception("subscription:https"))
                            }
                        } else {
                            currentCoroutineContext().ensureActive()
                            if (!session.markSubscriptionAbsent(identity, data))
                                return@withContext Result.failure(IllegalStateException("Account changed"))
                            SyncLog.add("错误: 服务器未返回订阅地址")
                            Result.failure(IllegalStateException("subscription:empty"))
                        }
                    } else {
                        Result.failure(Exception("panel:invalid"))
                    }
                } else {
                    SyncLog.add("获取订阅失败 (HTTP $code)")
                    Result.failure(Exception("subscription:http:$code"))
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                val reason = safeFailure(e)
                Log.w("V2BoardSync: Subscription request failed ($reason)")
                SyncLog.add(if (reason == "panel:html") "面板 API 返回网页而非 JSON，已拒绝；需要检查面板地址或重新登录"
                    else if (reason == "panel:invalid") "面板 API 响应格式无效，已拒绝"
                    else "获取订阅失败，请检查网络或重新登录")
                Result.failure(IllegalStateException(reason))
            }
        }.also { result ->
            if (result.isFailure) {
                val code = when (val reason = result.exceptionOrNull()?.message) {
                    "panel:html" -> 1
                    "panel:invalid" -> 2
                    "Not logged in", "panel:not_authenticated" -> 3
                    "subscription:empty" -> 6
                    "Account changed" -> 4
                    "subscription:https" -> 5
                    else -> reason?.removePrefix("subscription:http:")?.toIntOrNull()?.takeIf { it in 100..599 } ?: 0
                }
                D.record(D.Source.SUBSCRIPTION, D.Event.SUBSCRIPTION_FAILED, D.Level.WARNING, code)
            }
        }
    }

    suspend fun fetchUserInfo(identity: SessionIdentity = session.identity()): Result<Unit> {
        return withContext(Dispatchers.IO) {
            try {
                val auth = identity.auth
                if (auth.isBlank()) return@withContext Result.failure(IllegalStateException("panel:not_authenticated"))
                val balanceRequest = session.beginBalanceRefresh(identity)
                    ?: return@withContext Result.failure(IllegalStateException("Account changed"))

                val cleanAuth = auth.trim().removeSurrounding("\"").removeSurrounding("'")
                val (_, result) = sessionGet("/api/v1/user/info", identity, cleanAuth)
                val (code, data) = result

                if (code in 200..299) {
                    if (data != null) {
                        currentCoroutineContext().ensureActive()
                        val amount = PanelResponseKind.balance(data.opt("balance"))
                            ?: return@withContext Result.failure(IllegalStateException("panel:invalid"))
                        if (!session.updateBalance(identity, balanceRequest, amount, data.opt("email") as? String)) {
                            return@withContext Result.failure(IllegalStateException("Account changed"))
                        }
                    } else return@withContext Result.failure(IllegalStateException("panel:invalid"))
                    Result.success(Unit)
                } else {
                    Result.failure(Exception("subscription:http:$code"))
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
