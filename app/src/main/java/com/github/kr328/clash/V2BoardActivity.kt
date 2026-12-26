package com.github.kr328.clash

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.http.SslError
import android.webkit.*
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.design.V2BoardDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.v2board.V2BoardSync
import com.github.kr328.clash.v2board.SyncLog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asExecutor
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext

class V2BoardActivity : BaseActivity<V2BoardDesign>() {

    private val sync by lazy { V2BoardSync.getInstance(this) }
    private var pageLoaded = false
    @Volatile private var loginDetected = false
    private var requestSerial = 0
    private var pendingAuth: String? = null
    @Volatile private var destroyed = false
    private var failoverAttempted = false
    private var lastRequestedUrl = ""
    @Volatile
    private var lastLoadedHost = ""
    private val isLoginMode: Boolean
        get() = intent.getBooleanExtra(EXTRA_IS_LOGIN, false)

    internal fun isTrustedWebOrigin(): Boolean {
        val host = lastLoadedHost
        if (host.isBlank()) return false
        val trustedHosts = buildSet {
            val candidates = sync.config.getDomainList() + listOf(
                sync.getActiveUrl(),
            )
            for (raw in candidates) {
                if (raw.isBlank()) continue
                val normalized = if (raw.startsWith("http://") || raw.startsWith("https://")) raw else "https://$raw"
                runCatching { java.net.URI(normalized).host?.lowercase() }
                    .getOrNull()
                    ?.takeIf { it.isNotBlank() }
                    ?.let { add(it) }
            }
        }
        if (trustedHosts.isEmpty()) return false
        val current = host.lowercase()
        return current in trustedHosts
    }

    @SuppressLint("SetJavaScriptEnabled", "AddJavascriptInterface", "JavascriptInterface")
    override suspend fun main() {
        val design = V2BoardDesign(this)
        setContentDesign(design)

        onBackPressedDispatcher.addCallback(this, object : androidx.activity.OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (design.canGoBack()) {
                    design.goBack()
                } else {
                    isEnabled = false
                    finish()
                }
            }
        })

        val serverUrl = sync.getActiveUrl()
        if (serverUrl.isBlank()) {
            design.showNoServerUrl()
            while (isActive) {
                select<Unit> {
                    design.requests.onReceive {
                        when (it) {
                            V2BoardDesign.Request.Close -> finish()
                            V2BoardDesign.Request.Back -> {
                                if (design.canGoBack()) design.goBack() else finish()
                            }
                            V2BoardDesign.Request.Refresh -> design.reload()
                            V2BoardDesign.Request.OpenInBrowser -> {}
                        }
                    }
                }
            }
            return
        }

        val targetUrl = intent.getStringExtra(EXTRA_URL)
            ?: "$serverUrl/#/login"

        design.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                return false
            }
            
            override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
                pageLoaded = false
                if (!url.isNullOrBlank() && !url.startsWith("about:")) {
                    lastRequestedUrl = url
                    lastLoadedHost = ""
                }
                design.hideLoadError()
                if (url == null || !url.startsWith("https://", ignoreCase = true)) lastLoadedHost = ""
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                if (destroyed || pageLoaded || view == null || url == null) return
                val activeUrl = view.url ?: return
                if (!activeUrl.startsWith("https://", ignoreCase = true) ||
                    activeUrl.substringBefore('#') != url.substringBefore('#')) return
                lastLoadedHost = android.net.Uri.parse(activeUrl).host.orEmpty()
                if (!isTrustedWebOrigin()) return
                pageLoaded = true
                if (sync.session.isLoggedIn) {
                    forceInjectLocalStorage(view)
                }
                injectAuthDetector(view)

                // 如果已登录但页面停在登录页，强制跳转到仪表盘
                if (sync.session.isLoggedIn && url.contains("/login")) {
                    val serverUrl = sync.getActiveUrl()
                    val dashboardUrl = "$serverUrl/#/stage"
                    SyncLog.add("已登录但页面在登录页，跳转到仪表盘")
                    view.loadUrl(dashboardUrl)
                    return
                }

                // 如果已登录但还没有触发过登录检测，立即获取订阅信息
                if (!loginDetected && sync.session.isLoggedIn) {
                    loginDetected = true
                    // Opening the account dashboard must not activate a different subscription.
                    if (!isLoginMode && sync.session.v2boardProfileUuid.isNotBlank()) return
                    launch {
                        // 从页面获取后端地址
                        if (sync.config.serverUrl.isBlank()) {
                            view.evaluateJavascript(
                                "(window.EnvConfig && window.EnvConfig.serverUrl) || window.location.origin || '';"
                            ) { result ->
                                val url = result?.removeSurrounding("\"") ?: ""
                                if (sync.isConfiguredServer(url)) {
                                    sync.config.serverUrl = url
                                    sync.resetApi()
                                }
                            }
                        }
                        withContext(Dispatchers.Main) {
                            design?.showToast(
                                com.github.kr328.clash.design.R.string.v2board_fetching_subscription,
                                ToastDuration.Short
                            )
                            fetchSubscribeViaJs()
                        }
                    }
                }
            }

            override fun onReceivedSslError(
                view: WebView?,
                handler: SslErrorHandler?,
                error: SslError?
            ) {
                handler?.cancel()
                val errHost = error?.url?.let {
                    runCatching { java.net.URI(it).host.orEmpty() }.getOrDefault("")
                }.orEmpty()
                val mainHost = lastLoadedHost.ifBlank {
                    runCatching { java.net.URI(lastRequestedUrl).host.orEmpty() }.getOrDefault("")
                }
                val isMainFrame = errHost.isBlank() || mainHost.isBlank() || errHost.equals(mainHost, ignoreCase = true)
                if (isMainFrame) {
                    if (!failoverAttempted) {
                        failoverAttempted = true
                        val failedUrl = error?.url ?: lastRequestedUrl
                        launch(Dispatchers.IO) {
                            val currentActive = sync.getActiveUrl()
                            val newDomain = sync.findWorkingDomain(excludeUrl = currentActive)
                            withContext(Dispatchers.Main) {
                                if (newDomain != null && newDomain != currentActive) {
                                    val path = failedUrl.substringAfter(currentActive, "")
                                    design.hideLoadError()
                                    design.loadUrl("$newDomain$path")
                                } else {
                                    design.showLoadError()
                                }
                            }
                        }
                    } else {
                        design.showLoadError()
                    }
                }
            }

            override fun onReceivedError(
                view: WebView?,
                request: WebResourceRequest?,
                error: WebResourceError?
            ) {
                if (request?.isForMainFrame == true) {
                    val failedUrl = request.url?.toString() ?: lastRequestedUrl
                    if (!failoverAttempted) {
                        failoverAttempted = true
                        launch(Dispatchers.IO) {
                            val currentActive = sync.getActiveUrl()
                            val newDomain = sync.findWorkingDomain(excludeUrl = currentActive)
                            withContext(Dispatchers.Main) {
                                if (newDomain != null && newDomain != currentActive) {
                                    val path = failedUrl.substringAfter(currentActive, "")
                                    design.hideLoadError()
                                    design.loadUrl("$newDomain$path")
                                } else {
                                    design.showLoadError()
                                }
                            }
                        }
                    } else {
                        design.showLoadError()
                    }
                }
            }
        }

        design.addJavascriptInterface(
            AuthBridge(this@V2BoardActivity),
            "AndroidBridge"
        )

        lastRequestedUrl = targetUrl
        design.loadUrl(targetUrl)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStart -> {
                            if (pageLoaded && isTrustedWebOrigin()) {
                                design.evaluateAuthCheck()
                            }
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        V2BoardDesign.Request.Close -> finish()
                        V2BoardDesign.Request.Back -> {
                            if (design.canGoBack()) {
                                design.goBack()
                            } else {
                                finish()
                            }
                        }
                        V2BoardDesign.Request.Refresh -> {
                            failoverAttempted = false
                            design.hideLoadError()
                            val target = lastRequestedUrl.ifBlank { design.getCurrentUrl() }
                            if (target.isNotBlank() && !target.startsWith("about:")) {
                                design.loadUrl(target)
                            } else {
                                design.reload()
                            }
                        }
                        V2BoardDesign.Request.OpenInBrowser -> {
                            val url = design.getCurrentUrl()
                            if (url.isNotBlank()) {
                                try {
                                    startActivity(
                                        android.content.Intent(
                                            android.content.Intent.ACTION_VIEW,
                                            android.net.Uri.parse(url)
                                        )
                                    )
                                } catch (_: Exception) {}
                            }
                        }
                    }
                }
            }
        }
    }

    // 强制注入 localStorage，确保第二次进入时不需要重新登录
    private fun forceInjectLocalStorage(webView: WebView) {
        val savedAuth = sync.session.authData
        if (savedAuth.isBlank()) {
            return
        }

        val quotedAuth = org.json.JSONObject.quote(savedAuth)
        val js = """
            (function() {
                try {
                    var auth = $quotedAuth;
                    var value = JSON.stringify({value: auth});
                    localStorage.setItem('__AURORA__authorization', value);
                    localStorage.setItem('authorization', value);
                    localStorage.setItem('auth_data', value);
                } catch(e) {
                    console.log('V2Board inject error: ' + e.message);
                }
            })();
        """.trimIndent()
        webView.evaluateJavascript(js, null)
    }

    private fun injectAuthDetector(webView: WebView) {
        val js = """
            (function() {
                if (window.__lxAuthDetectorInstalled) return;
                window.__lxAuthDetectorInstalled = true;
                var poll = null;
                var _detected = false;

                // 获取后端API地址：优先从EnvConfig，其次用当前页面地址
                function getApiUrl() {
                    try {
                        var envUrl = (window.EnvConfig && window.EnvConfig.serverUrl) || '';
                        if (envUrl && envUrl.indexOf('http') === 0) return envUrl;
                    } catch(e) {}
                    return window.location.origin || '';
                }

                function handleAuthData(authData, token) {
                    if (_detected || !authData) return;
                    _detected = true;
                    if (poll !== null) clearInterval(poll);
                    try {
                        AndroidBridge.onAuthData(authData, token || '', getApiUrl());
                    } catch(e) {}
                }

                // 1. Intercept fetch API responses
                var origFetch = window.fetch;
                if (origFetch) {
                    window.fetch = function() {
                        return origFetch.apply(this, arguments).then(function(response) {
                            try {
                                var url = (typeof arguments[0] === 'string') ? arguments[0] : (arguments[0].url || '');
                                if (url.indexOf('/passport/auth/login') !== -1 || url.indexOf('/passport/auth/token2Login') !== -1) {
                                    response.clone().json().then(function(data) {
                                        if (data && data.data && data.data.auth_data) {
                                            handleAuthData(data.data.auth_data, data.data.token);
                                        }
                                    }).catch(function() {});
                                }
                            } catch(e) {}
                            return response;
                        });
                    };
                }

                // 2. Intercept XMLHttpRequest responses
                var origOpen = XMLHttpRequest.prototype.open;
                var origSend = XMLHttpRequest.prototype.send;
                XMLHttpRequest.prototype.open = function(method, url) {
                    this._url = url;
                    return origOpen.apply(this, arguments);
                };
                XMLHttpRequest.prototype.send = function() {
                    this.addEventListener('load', function() {
                        try {
                            if (this._url && (this._url.indexOf('/passport/auth/login') !== -1 || this._url.indexOf('/passport/auth/token2Login') !== -1)) {
                                var data = JSON.parse(this.responseText);
                                if (data && data.data && data.data.auth_data) {
                                    handleAuthData(data.data.auth_data, data.data.token);
                                }
                            }
                        } catch(e) {}
                    });
                    return origSend.apply(this, arguments);
                };

                // 3. Intercept localStorage.setItem for authorization key
                // AuroraForV2board uses vue-ls with namespace __AURORA__
                // vue-ls 用 JSON.stringify({value: v}) 存储
                var origSetItem = localStorage.setItem;
                localStorage.setItem = function(key, value) {
                    origSetItem.call(localStorage, key, value);
                    if ((key === 'authorization' || key === '__AURORA__authorization') && value) {
                        // vue-ls 格式: {"value":"xxx"}，需要提取 .value
                        var cleanValue = value;
                        try {
                            var parsed = JSON.parse(value);
                            if (parsed && typeof parsed === 'object' && parsed.value) {
                                cleanValue = parsed.value;
                            } else if (typeof parsed === 'string') {
                                cleanValue = parsed;
                            }
                        } catch(e) {}
                        if (cleanValue && typeof cleanValue === 'string') {
                            handleAuthData(cleanValue, '');
                        }
                    }
                };

                // 4. Poll localStorage for authorization key
                // AuroraForV2board stores auth_data with __AURORA__ namespace
                function checkExisting() {
                    try {
                        var auth = localStorage.getItem('__AURORA__authorization') || '';
                        if (!auth) {
                            auth = localStorage.getItem('authorization') || '';
                        }
                        if (!auth) {
                            auth = localStorage.getItem('auth_data') || '';
                        }
                        if (auth) {
                            // vue-ls 格式: {"value":"xxx"}，需要提取 .value
                            try {
                                var parsed = JSON.parse(auth);
                                if (parsed && typeof parsed === 'object' && parsed.value) {
                                    auth = parsed.value;
                                } else if (typeof parsed === 'string') {
                                    auth = parsed;
                                }
                            } catch(e) {}
                            if (auth && typeof auth === 'string') {
                                handleAuthData(auth, '');
                            }
                        }
                    } catch(e) {}
                }
                checkExisting();
                if (!_detected) poll = setInterval(function() {
                    if (!document.hidden) checkExisting();
                }, 2000);
            })();
        """.trimIndent()
        webView.evaluateJavascript(js, null)
    }

    class AuthBridge(private val activity: V2BoardActivity) {
        @JavascriptInterface
        fun onAuthData(authData: String, token: String, serverUrl: String) {
            if (activity.destroyed || activity.design == null) return
            if (!activity.isTrustedWebOrigin()) {
                Log.w("V2Board: Rejected onAuthData from untrusted origin")
                return
            }
            if (authData.isBlank()) return

            // 清理 auth_data：处理 vue-ls 的 {"value":"JWT"} 格式
            var cleanAuth = authData.trim().removeSurrounding("\"").removeSurrounding("'")
            // 如果仍然是 JSON 对象格式，尝试提取 value 字段
            if (cleanAuth.startsWith("{") && cleanAuth.contains("\"value\"")) {
                try {
                    val json = org.json.JSONObject(cleanAuth)
                    cleanAuth = json.optString("value", cleanAuth)
                } catch (_: Exception) {}
            }
            if (cleanAuth.isBlank()) return

            if (activity.loginDetected) return
            activity.loginDetected = true
            activity.sync.session.save(cleanAuth, token, "")

            Log.d("V2Board: onAuthData called")
            SyncLog.add("登录成功，获取到认证信息")
            SyncLog.add("后端地址: ${SyncLog.maskUrl(serverUrl)}")

            // 强制持久化 Cookie，确保下次不丢失登录状态
            try {
                android.webkit.CookieManager.getInstance().flush()
            } catch (_: Exception) {}

            // Only use a configured HTTPS backend.
            if (activity.sync.isConfiguredServer(serverUrl)) {
                activity.sync.config.serverUrl = serverUrl
                activity.sync.resetApi()
                Log.d("V2Board: Saved backend URL")
            }

            activity.launch {
                withContext(Dispatchers.Main) {
                    activity.design?.showToast(
                        com.github.kr328.clash.design.R.string.v2board_login_success_syncing,
                        ToastDuration.Short
                    )
                    // 登录成功后立即获取订阅，不再固定等待
                    SyncLog.add("登录成功，立即获取订阅...")
                    activity.fetchSubscribeViaJs()
                }
            }
        }

        @JavascriptInterface
        fun onSubscribeUrl(subscribeUrl: String, metadata: String, requestId: Int) {
            if (activity.destroyed || !activity.isTrustedWebOrigin() || subscribeUrl.isBlank()) return
            activity.launch {
                if (requestId != activity.requestSerial || !activity.isTrustedWebOrigin()) return@launch
                val auth = activity.pendingAuth ?: return@launch
                activity.pendingAuth = null
                val data = runCatching { org.json.JSONObject(metadata) }.getOrNull() ?: return@launch
                if (!activity.sync.session.updateSubscription(auth, data)) return@launch
                // Reuse the getSubscribe response. Do not request the same URL a second time.
                val syncResult = V2BoardAutoSync.sync(activity, subscribeUrl, auth)
                if (activity.sync.session.authData != auth) return@launch
                if (syncResult.isSuccess) activity.launch { activity.sync.fetchUserInfo() }

                withContext(Dispatchers.Main) {
                    if (syncResult.isSuccess) {
                        activity.design?.showToast(
                            syncResult.getOrNull() ?: activity.getString(com.github.kr328.clash.design.R.string.v2board_sync_done),
                            ToastDuration.Short
                        )
                        
                        // 订阅同步成功后，跳转到仪表盘页面
                        val serverUrl = activity.sync.getActiveUrl()
                        val dashboardUrl = "$serverUrl/#/stage"
                        SyncLog.add("订阅同步成功，跳转到仪表盘: ${SyncLog.maskUrl(dashboardUrl)}")
                        activity.design?.loadUrl(dashboardUrl)
                    } else {
                        val error = syncResult.exceptionOrNull()
                        val errorMsg = if (error?.message != null) {
                            error.message
                        } else {
                            error?.javaClass?.simpleName ?: activity.getString(com.github.kr328.clash.design.R.string.unknown_error)
                        }
                        Log.w("V2Board: Sync failed: $errorMsg")
                        SyncLog.add("同步失败: $errorMsg")
                        activity.design?.showToast(
                            activity.getString(com.github.kr328.clash.design.R.string.sync_subscription_failed, errorMsg),
                            ToastDuration.Long
                        )
                    }
                }
            }
        }

        @JavascriptInterface
        fun onSubscribeError(error: String, requestId: Int) {
            if (activity.destroyed || activity.design == null || !activity.isTrustedWebOrigin()) return
            activity.launch {
                if (requestId != activity.requestSerial || activity.pendingAuth != activity.sync.session.authData) return@launch
                activity.pendingAuth = null
                SyncLog.add("获取订阅失败")
                withContext(Dispatchers.Main) {
                    activity.design?.showToast(
                        activity.getString(com.github.kr328.clash.design.R.string.v2board_fetch_subscribe_failed, error),
                        ToastDuration.Long
                    )
                }
            }
        }

        @JavascriptInterface
        fun onLogout() {
            if (activity.destroyed || !activity.isTrustedWebOrigin()) {
                Log.w("V2Board: Rejected onLogout from untrusted origin")
                return
            }
            activity.sync.session.clear()
            activity.loginDetected = false
            activity.launch {
                activity.requestSerial++
                activity.pendingAuth = null
                withContext(Dispatchers.Main) {
                    activity.design?.showToast(
                        com.github.kr328.clash.design.R.string.v2board_logged_out,
                        ToastDuration.Short
                    )
                }
            }
        }

        @JavascriptInterface
        fun getAboutInfo(): String {
            return try {
                val pkg = activity.packageManager.getPackageInfo(activity.packageName, 0)
                "${pkg.versionName ?: "N/A"}|${activity.packageName}"
            } catch (_: Exception) {
                "N/A|N/A"
            }
        }

    }

    // 用 WebView JavaScript 调用前端 API 获取订阅URL
    // 完全模拟前端 AuroraForV2board 的逻辑
    private fun fetchSubscribeViaJs() {
        if (!isTrustedWebOrigin() || !sync.session.isLoggedIn) return
        val requestId = ++requestSerial
        pendingAuth = sync.session.authData
        val serverUrl = sync.getActiveUrl()
        val js = """
            (function() {
                try {
                    // 兼容多种 localStorage key：AuroraForV2board 的 __AURORA__authorization，
                    // 以及标准的 authorization 和 auth_data
                    var keys = ['__AURORA__authorization', 'authorization', 'auth_data'];
                    var auth = '';
                    for (var i = 0; i < keys.length; i++) {
                        var val = localStorage.getItem(keys[i]);
                        if (val) {
                            // vue-ls 格式: {"value":"xxx"}，需要解析提取 .value
                            try {
                                var parsed = JSON.parse(val);
                                if (parsed && typeof parsed === 'object' && parsed.value) {
                                    auth = parsed.value;
                                } else if (typeof parsed === 'string') {
                                    auth = parsed;
                                } else {
                                    auth = val;
                                }
                            } catch(e) { auth = val; }
                            if (auth && typeof auth === 'string' && auth.length > 10) {
                                break;
                            }
                        }
                    }
                    if (!auth || typeof auth !== 'string' || auth.length < 10) {
                        AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_no_auth))}, $requestId);
                        return;
                    }
                    // API 使用后端地址（与前端 n["l"] 一致）
                    var baseUrl = ${org.json.JSONObject.quote(serverUrl)} || window.location.origin;
                    // Send auth via Authorization header (supported by V2Board User middleware)
                    // to avoid leaking credentials into URL query strings / access logs.
                    var apiUrl = baseUrl + '/api/v1/user/getSubscribe';
                    fetch(apiUrl, {
                        method: 'GET',
                        headers: {
                            'Accept': 'application/json',
                            'Authorization': auth
                        }
                    }).then(function(r) { return r.json(); })
                    .then(function(json) {
                        if (json && json.data) {
                            var subscribeUrl = json.data.subscribe_url || '';
                            var token = json.data.token || '';
                            var email = json.data.email || '';
                            // 使用 baseUrl 而不是 location.origin 来构造订阅 URL
                            var finalUrl = subscribeUrl || (token ? baseUrl + '/api/v1/client/subscribe?token=' + encodeURIComponent(token) : '');
                            if (finalUrl) {
                                // 同时保存 email 到 localStorage，方便后续使用
                                localStorage.setItem('_last_email', email);
                                var metadata = JSON.stringify({
                                    email: email,
                                    plan: {name: (json.data.plan && json.data.plan.name) || ''},
                                    expired_at: json.data.expired_at || 0,
                                    reset_day: json.data.reset_day || 0
                                });
                                AndroidBridge.onSubscribeUrl(finalUrl, metadata, $requestId);
                            } else {
                                AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_no_subscribe_url))}, $requestId);
                            }
                        } else {
                            var msg = (json && (json.message || json.msg)) || '';
                            AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_server))} + msg, $requestId);
                        }
                    }).catch(function(e) {
                        AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_request))} + (e.message || e), $requestId);
                    });
                } catch(e) {
                    AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_script))} + e.message, $requestId);
                }
            })();
        """.trimIndent()
        design?.evaluateJavascript(js)
    }

    override fun finish() {
        if (isLoginMode && !loginDetected) {
            setResult(Activity.RESULT_CANCELED)
        }
        super.finish()
    }

    override fun onDestroy() {
        destroyed = true
        // Cookie storage is shared across WebViews and survives view destruction.
        val cookies = CookieManager.getInstance()
        Dispatchers.IO.asExecutor().execute {
            runCatching { cookies.flush() }
        }
        design?.destroyWebView()
        super.onDestroy()
    }

    companion object {
        const val EXTRA_URL = "v2board_url"
        const val EXTRA_IS_LOGIN = "v2board_is_login"

        fun createIntent(context: Context, url: String? = null, isLogin: Boolean = false): Intent {
            return Intent(context, V2BoardActivity::class.java).apply {
                if (url != null) {
                    putExtra(EXTRA_URL, url)
                }
                if (isLogin) {
                    putExtra(EXTRA_IS_LOGIN, true)
                }
            }
        }

        private fun getBaseUrl(context: Context): String {
            val sync = V2BoardSync.getInstance(context)
            return sync.getActiveUrl()
        }

        fun openLogin(context: Context): Intent {
            val sync = V2BoardSync.getInstance(context)
            val url = getBaseUrl(context)
            // 已登录时打开用户仪表盘，未登录时打开登录页
            return if (sync.session.isLoggedIn) {
                createIntent(context, "$url/#/stage", isLogin = false)
            } else {
                createIntent(context, "$url/#/login", isLogin = true)
            }
        }

        fun openAbout(context: Context): Intent {
            return createIntent(context, "file:///android_asset/about.html")
        }

        fun openKnowledge(context: Context): Intent {
            val url = getBaseUrl(context)
            return createIntent(context, "$url/#/stage/knowledge")
        }
    }
}
