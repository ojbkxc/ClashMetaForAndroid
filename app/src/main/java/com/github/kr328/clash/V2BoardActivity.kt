package com.github.kr328.clash

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.http.SslError
import android.os.Bundle
import android.view.View
import android.webkit.*
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.design.V2BoardDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.util.withProfile
import com.github.kr328.clash.v2board.V2BoardSync
import com.github.kr328.clash.v2board.SyncLog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext

class V2BoardActivity : BaseActivity<V2BoardDesign>() {

    private val sync by lazy { V2BoardSync.getInstance(this) }
    private var pageLoaded = false
    private var loginDetected = false
    private var destroyed = false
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
                sync.config.serverUrl,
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
        return trustedHosts.any { allowed -> current == allowed || current.endsWith(".$allowed") }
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
                    lastLoadedHost = runCatching { java.net.URI(url).host.orEmpty() }.getOrDefault("")
                }
                design.hideLoadError()
                // 在页面开始加载时注入 localStorage
                // 确保前端 router guard 检查时能读取到登录凭证
                if (view != null && url != null && !url.startsWith("file://")) {
                    // 强制注入保存的 auth_data，不检查 localStorage 是否已有值
                    // 这确保了第二次进入时不需要重新登录
                    forceInjectLocalStorage(view)
                }
            }

            override fun onPageFinished(view: WebView?, url: String?) {
                if (!pageLoaded && view != null) {
                    pageLoaded = true
                    if (url != null && !url.startsWith("file://")) {
                        // localStorage 已在 onPageStarted 中注入，这里只注入登录检测
                        injectAuthDetector(view)
                        
                        // 页面加载完成后再次注入 localStorage（防止 onPageStarted 的注入时机太早）
                        // 这是一个额外的保险措施
                        if (sync.session.isLoggedIn) {
                            forceInjectLocalStorage(view)
                        }

                        // 如果已登录但页面停在登录页，强制跳转到仪表盘
                        if (sync.session.isLoggedIn && url.contains("/login")) {
                            val serverUrl = sync.config.serverUrl.ifBlank { sync.getActiveUrl() }
                            val dashboardUrl = "$serverUrl/#/stage"
                            SyncLog.add("已登录但页面在登录页，跳转到仪表盘")
                            view.loadUrl(dashboardUrl)
                            return
                        }

                        // 如果已登录但还没有触发过登录检测，立即获取订阅信息
                        if (!loginDetected && sync.session.isLoggedIn) {
                            loginDetected = true
                            launch {
                                // 从页面获取后端地址
                                if (sync.config.serverUrl.isBlank()) {
                                    view.evaluateJavascript(
                                        "(window.EnvConfig && window.EnvConfig.serverUrl) || window.location.origin || '';"
                                    ) { result ->
                                        val url = result?.removeSurrounding("\"") ?: ""
                                        if (url.isNotBlank() && url.startsWith("http")) {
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
                                    design.showLoadError(null)
                                }
                            }
                        }
                    } else {
                        design.showLoadError(null)
                    }
                }
            }

            override fun onReceivedError(
                view: WebView?,
                request: WebResourceRequest?,
                error: WebResourceError?
            ) {
                if (request?.isForMainFrame == true) {
                    val errorDesc = if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.M) {
                        error?.description?.toString()
                    } else null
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
                                    design.showLoadError(errorDesc)
                                }
                            }
                        }
                    } else {
                        design.showLoadError(errorDesc)
                    }
                }
            }
        }

        design.addJavascriptInterface(
            AuthBridge(this@V2BoardActivity),
            "AndroidBridge"
        )

        lastRequestedUrl = targetUrl
        lastLoadedHost = runCatching { java.net.URI(targetUrl).host.orEmpty() }.getOrDefault("")
        design.loadUrl(targetUrl)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStart -> {
                            if (pageLoaded) {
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

    // 将已保存的 auth_data 注入到 WebView 的 localStorage
    // 确保前端 router guard 能读取到登录状态
    private fun syncLocalStorageWithBackend(webView: WebView) {
        val savedAuth = sync.session.authData
        val js = """
            (function() {
                try {
                    var keys = ['__AURORA__authorization', 'authorization', 'auth_data'];
                    var existing = '';
                    for (var i = 0; i < keys.length; i++) {
                        var val = localStorage.getItem(keys[i]);
                        if (val) {
                            // vue-ls 格式: {"value":"xxx"}
                            try {
                                var parsed = JSON.parse(val);
                                if (parsed && typeof parsed === 'object' && parsed.value) {
                                    existing = parsed.value;
                                } else if (typeof parsed === 'string') {
                                    existing = parsed;
                                } else {
                                    existing = val;
                                }
                            } catch(e) { existing = val; }
                            if (existing) break;
                        }
                    }
                    if (existing && typeof existing === 'string' && existing.length > 10) {
                        // localStorage 有值，回传给 native 保存
                        AndroidBridge.onLocalStorageAuth(existing);
                    } else if ('${savedAuth.replace("'", "\\'")}'.length > 10) {
                        // localStorage 为空，注入保存的值
                        var key = '__AURORA__authorization';
                        var value = JSON.stringify({value: '${savedAuth.replace("'", "\\'")}'});
                        localStorage.setItem(key, value);
                    }
                } catch(e) { AndroidBridge.log('syncAuth error: ' + e.message); }
            })();
        """.trimIndent()
        webView.evaluateJavascript(js, null)
    }

    private fun injectAuthDetector(webView: WebView) {
        val js = """
            (function() {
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
                setInterval(checkExisting, 2000);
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
            if (activity.loginDetected) return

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

            // 如果已登录且 auth_data 相同，不重复触发同步
            val existingAuth = activity.sync.session.authData
            if (existingAuth.isNotBlank() && existingAuth == cleanAuth && activity.loginDetected) {
                activity.loginDetected = true
                SyncLog.add("已登录，跳过重复同步")
                return
            }

            // 如果 auth_data 变化了，说明切换了账户，清除旧账号缓存信息
            if (existingAuth.isNotBlank() && existingAuth != cleanAuth) {
                SyncLog.add("检测到账户切换，清除旧缓存")
                activity.sync.session.planName = ""
                activity.sync.session.resetDay = 0
                activity.sync.session.balance = 0
                activity.sync.session.expiredAt = 0L
            }

            activity.loginDetected = true
            activity.sync.session.save(cleanAuth, token, "")

            Log.d("V2Board: onAuthData called")
            SyncLog.add("登录成功，获取到认证信息")
            SyncLog.add("后端地址: ${SyncLog.maskUrl(serverUrl)}")

            // 强制持久化 Cookie，确保下次不丢失登录状态
            try {
                android.webkit.CookieManager.getInstance().flush()
            } catch (_: Exception) {}

            // 保存后端API地址
            if (serverUrl.isNotBlank()) {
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
        fun onSubscribeUrl(subscribeUrl: String, email: String) {
            if (activity.destroyed || activity.design == null) return
            if (!activity.isTrustedWebOrigin()) {
                Log.w("V2Board: Rejected onSubscribeUrl from untrusted origin")
                return
            }
            if (subscribeUrl.isBlank()) return
            
            Log.d("V2Board: onSubscribeUrl called, email=$email, url=${SyncLog.maskUrl(subscribeUrl)}")
            SyncLog.add("获取到订阅URL: ${SyncLog.maskUrl(subscribeUrl)}")
            
            // 如果邮箱变了，说明切换了账号，清除旧账号缓存
            val oldEmail = activity.sync.session.email
            if (oldEmail.isNotBlank() && email != oldEmail) {
                activity.sync.session.planName = ""
                activity.sync.session.resetDay = 0
                activity.sync.session.balance = 0
                activity.sync.session.expiredAt = 0L
                SyncLog.add("检测到账号切换: $oldEmail → $email")
            }
            
            // 保存邮箱（无论是否为空）
            if (email.isNotBlank()) {
                activity.sync.session.email = email
                SyncLog.add("用户邮箱: $email")
            }

            activity.launch {
                Log.d("V2Board: Starting sync")
                val syncResult = V2BoardAutoSync.sync(activity, subscribeUrl, email)

                // 同步订阅后，重新获取用户信息
                // fetchSubscribeUrl 会更新 email、planName、expiredAt
                // fetchUserInfo 会更新 balance
                // 必须在这里等待获取完成后再通知 UI 更新
                try {
                    if (syncResult.isSuccess) {
                        activity.sync.fetchSubscribeUrl()
                        activity.sync.fetchUserInfo()
                        SyncLog.add("已重新获取用户信息")
                        // 刷新 session 缓存，确保 MainActivity 读取到最新数据
                        Log.d("V2Board: User info updated, plan=${activity.sync.session.planName}, balance=${activity.sync.session.balance}")
                    }
                } catch (_: Exception) {
                    Log.w("V2Board: Failed to fetch user info after sync")
                }

                withContext(Dispatchers.Main) {
                    if (syncResult.isSuccess) {
                        Log.d("V2Board: Sync succeeded: ${syncResult.getOrNull()}")
                        SyncLog.add("同步成功: ${syncResult.getOrNull()}")
                        activity.design?.showToast(
                            syncResult.getOrNull() ?: activity.getString(com.github.kr328.clash.design.R.string.v2board_sync_done),
                            ToastDuration.Short
                        )
                        
                        // 订阅同步成功后，跳转到仪表盘页面
                        val serverUrl = activity.sync.config.serverUrl.ifBlank { activity.sync.getActiveUrl() }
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
        fun log(message: String) {
            Log.d("V2Board JS: $message")
            SyncLog.add("JS: $message")
        }

        @JavascriptInterface
        fun onSubscribeError(error: String) {
            if (activity.destroyed || activity.design == null) return
            Log.w("V2Board: onSubscribeError: $error")
            SyncLog.add("获取订阅失败: $error")
            activity.launch {
                withContext(Dispatchers.Main) {
                    activity.design?.showToast(
                        activity.getString(com.github.kr328.clash.design.R.string.v2board_fetch_subscribe_failed, error),
                        ToastDuration.Long
                    )
                }
            }
        }

        @JavascriptInterface
        fun onLocalStorageAuth(authData: String) {
            if (activity.destroyed) return
            if (!activity.isTrustedWebOrigin()) {
                Log.w("V2Board: Rejected onLocalStorageAuth from untrusted origin")
                return
            }
            if (authData.isBlank() || authData.length < 10) return
            val existing = activity.sync.session.authData
            
            // 检查 auth_data 是否变化
            if (existing != authData) {
                activity.sync.session.save(authData, "", "")
                Log.d("V2Board: Saved refreshed auth_data from localStorage")
                SyncLog.add("检测到认证信息，已同步保存")
                // 强制持久化 Cookie
                try {
                    android.webkit.CookieManager.getInstance().flush()
                } catch (_: Exception) {}
            }
            
            // 设置 loginDetected，确保后续流程正确执行
            activity.loginDetected = true
            
            // 如果还没有获取过订阅，立即获取
            // 这解决了第二次进入时不需要重新登录的问题
            if (activity.sync.session.planName.isBlank() && activity.sync.session.expiredAt == 0L) {
                activity.launch {
                    SyncLog.add("检测到已登录，获取订阅信息...")
                    activity.fetchSubscribeViaJs()
                }
            }
        }

        @JavascriptInterface
        fun onLogout() {
            if (!activity.isTrustedWebOrigin()) {
                Log.w("V2Board: Rejected onLogout from untrusted origin")
                return
            }
            activity.sync.session.clear()
            activity.loginDetected = false
            activity.launch {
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
        val serverUrl = sync.config.serverUrl.ifBlank { sync.getActiveUrl() }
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
                        AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_no_auth))});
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
                        console.log('V2Board API response:', JSON.stringify(json));
                        if (json && json.data) {
                            var subscribeUrl = json.data.subscribe_url || '';
                            var token = json.data.token || '';
                            var email = json.data.email || '';
                            console.log('V2Board email from API:', email);
                            // 使用 baseUrl 而不是 location.origin 来构造订阅 URL
                            var finalUrl = subscribeUrl || (baseUrl + '/api/v1/client/subscribe?token=' + token);
                            if (finalUrl) {
                                console.log('V2Board calling onSubscribeUrl with email:', email);
                                // 同时保存 email 到 localStorage，方便后续使用
                                localStorage.setItem('_last_email', email);
                                AndroidBridge.onSubscribeUrl(finalUrl, email);
                            } else {
                                AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_no_subscribe_url))});
                            }
                        } else {
                            var msg = json.message || json.msg || JSON.stringify(json);
                            AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_server))} + msg);
                        }
                    }).catch(function(e) {
                        AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_request))} + (e.message || e));
                    });
                } catch(e) {
                    AndroidBridge.onSubscribeError(${org.json.JSONObject.quote(getString(com.github.kr328.clash.design.R.string.v2board_err_script))} + e.message);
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
        // 移除 JS 接口防止回调访问已销毁的 Activity
        // 不销毁 WebView，保留 cookie 和缓存状态避免重复登录
        try {
            design?.removeJavascriptInterface("AndroidBridge")
        } catch (_: Exception) {}
        // 强制持久化 Cookie，确保下次打开 WebView 时登录状态不丢失
        try {
            android.webkit.CookieManager.getInstance().flush()
        } catch (_: Exception) {}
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
