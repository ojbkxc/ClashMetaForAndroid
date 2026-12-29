package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslError
import android.webkit.*
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.github.kr328.clash.design.V2BoardDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.service.SubscriptionFailure
import com.github.kr328.clash.v2board.PanelEndpoints
import com.github.kr328.clash.v2board.PanelOrigin
import com.github.kr328.clash.v2board.SessionIdentity
import com.github.kr328.clash.v2board.V2BoardSync
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import java.io.ByteArrayInputStream
import java.util.concurrent.atomic.AtomicBoolean
import com.github.kr328.clash.design.R as DesignR

class V2BoardActivity : BaseActivity<V2BoardDesign>() {
    private val sync by lazy { V2BoardSync.getInstance(this) }
    private var loginDetected = false
    private var destroyed = false
    private var bridgeInstalled = false
    private var panelBrowser: PanelBrowserSession? = null
    private val isLoginMode: Boolean get() = intent.getBooleanExtra(EXTRA_IS_LOGIN, false)

    override suspend fun main() {
        val origins = sync.configuredOrigins()
        // Only new/fresh login may select another frontend, before any credentials exist
        // in its private pair-bound WebView. Saved sessions use the verified frontend/API pair.
        val requestedUrl = intent.getStringExtra(EXTRA_URL)
        val probe = if (isLoginMode && requestedUrl == null && origins.isNotEmpty()) {
            val dialog = com.google.android.material.dialog.MaterialAlertDialogBuilder(this)
                .setMessage(DesignR.string.panel_checking_servers).setCancelable(false).show()
            // If the user explicitly re-signs in after an API error, prefer a different
            // configured healthy origin rather than opening the failing one again.
            val exclude = intent.getStringExtra(EXTRA_RELOGIN_ORIGIN)
            try { sync.findWorkingDomain(exclude) } finally { dialog.dismiss() }
        } else null
        val origin = if (isLoginMode) {
            probe ?: PanelOrigin.of(requestedUrl)?.takeIf { it in origins } ?: origins.firstOrNull().orEmpty()
        } else sync.getActiveUrl()
        if (isFinishing || isDestroyed) return
        val apiOrigin = PanelEndpoints.apiFor(origin).orEmpty()
        val browser = PanelBrowserSession(this, origin, apiOrigin)
        panelBrowser = browser
        var isolated = false
        WebView.setWebContentsDebuggingEnabled(false)
        val design = V2BoardDesign(this) { isolated = browser.attach(it) }
        setContentDesign(design)
        val target = requestedUrl ?: "$origin/#/login"
        var currentPage: String? = null
        var lastPage = target
        var navigationFailed = false
        val apiMismatchNotified = AtomicBoolean(false)
        // Only the panel that owns the displayed session may clear it. A second window
        // may have switched accounts, even on the same frontend, since this one opened.
        var displayedIdentity = sync.session.identity()
        fun ownsSession(): Boolean = displayedIdentity.origin == origin && displayedIdentity.apiOrigin == apiOrigin &&
            sync.session.isCurrent(displayedIdentity)
        suspend fun signOut() {
            if (!ownsSession()) { finish(); return }
            if (!browser.signOut(design.webView, isolated)) {
                if (isolated && !browser.isCurrent()) { finish(); return }
                design.showToast(com.github.kr328.clash.service.R.string.subscription_issue_storage, ToastDuration.Long)
                return
            }
            sync.session.clear()
            D.record(D.Source.ACCOUNT, D.Event.SIGN_OUT)
            loginDetected = false
            finish()
        }
        design.setSignOutVisible(ownsSession())
        val allowedPage: (String?) -> Boolean = { origin in origins && PanelEndpoints.allowsPage(origin, it) }

        onBackPressedDispatcher.addCallback(this, object : androidx.activity.OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (design.canGoBack()) design.goBack() else { isEnabled = false; finish() }
            }
        })
        val bridgeAvailable = isolated && WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)
        val loginGate = PanelLoginGate()
        if (origin in origins && PanelEndpoints.isBound(origin, apiOrigin) && bridgeAvailable) {
            // At most one verification is in flight and one newer candidate is retained.
            // A delayed response may not log in an earlier account or a page already left.
            data class Candidate(val ticket: Long, val auth: String, val before: SessionIdentity) {
                override fun toString() = "Candidate(redacted)"
            }
            val candidates = Channel<Candidate>(Channel.CONFLATED)
            launch {
                for (candidate in candidates) {
                    val (ticket, auth, before) = candidate
                    if (destroyed || isFinishing || loginDetected || !loginGate.isLatest(ticket) ||
                        !browser.isCurrent() || !allowedPage(currentPage) || !allowedPage(design.webView.url) ||
                        sync.session.identity() != before) continue
                    D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_STARTED)
                    val checked = sync.verifyLogin(origin, apiOrigin, auth)
                    if (destroyed || isFinishing || !loginGate.isLatest(candidate.ticket) || !browser.isCurrent() || !allowedPage(currentPage) ||
                        !allowedPage(design.webView.url) || sync.session.identity() != before) continue
                    if (checked.isFailure) {
                        D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_FAILED, D.Level.WARNING)
                        design.showToast(SubscriptionFailure.message(this@V2BoardActivity, checked.exceptionOrNull()), ToastDuration.Long)
                        continue
                    }
                    sync.session.save(auth, "", "", origin, apiOrigin)
                    val identity = sync.session.identity()
                    if (identity.auth != auth || identity.origin != origin || identity.apiOrigin != apiOrigin) continue
                    displayedIdentity = identity
                    loginDetected = true
                    D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_SUCCEEDED)
                    setResult(Activity.RESULT_OK)
                    design.setSignOutVisible(true)
                    design.showToast(DesignR.string.v2board_login_success_syncing, ToastDuration.Short)
                    val result = sync.fetchSubscribeUrl(identity).fold(
                        onSuccess = { V2BoardAutoSync.sync(this@V2BoardActivity, it, identity) },
                        onFailure = { Result.failure(it) },
                    )
                    if (destroyed || isFinishing || !sync.session.isCurrent(identity)) continue
                    if (result.isSuccess) {
                        design.showToast(result.getOrNull().orEmpty(), ToastDuration.Short)
                        design.loadUrl("$origin/#/stage")
                    } else {
                        design.showToast(SubscriptionFailure.message(this@V2BoardActivity, result.exceptionOrNull()), ToastDuration.Long)
                    }
                }
            }
            WebViewCompat.addWebMessageListener(design.webView, "ClashPanelSession", setOf(origin)) {
                view, message, sourceOrigin, mainFrame, _ ->
                // The WebView supplies both frame identity and origin. JS cannot assert either.
                if (destroyed || isFinishing || !browser.isCurrent() || !mainFrame || !allowedPage(sourceOrigin.toString()) ||
                    !allowedPage(currentPage) || !allowedPage(view.url) || loginDetected ||
                    !isLoginMode || message.type != androidx.webkit.WebMessageCompat.TYPE_STRING) return@addWebMessageListener
                if (message.data == "") {
                    loginGate.invalidate() // The trusted document removed its candidate while a check was in flight.
                    return@addWebMessageListener
                }
                val auth = message.data?.takeIf { it.isNotBlank() && it.length <= 16384 &&
                    it.none { c -> c.code < 32 || c.code == 127 } } ?: return@addWebMessageListener
                candidates.trySend(Candidate(loginGate.next(), auth, sync.session.identity()))
            }
            bridgeInstalled = true
        }

        design.webViewClient = object : WebViewClient() {
            @Deprecated("Legacy WebView callback")
            override fun shouldOverrideUrlLoading(view: WebView?, url: String?): Boolean = !allowedPage(url)
            override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean =
                if (request?.isForMainFrame != false) !allowedPage(request?.url?.toString())
                else !allowedPage(request.url.toString())
            override fun shouldInterceptRequest(view: WebView?, request: WebResourceRequest?): WebResourceResponse? {
                request ?: return null
                val url = request.url
                if (url.scheme == "data" || url.scheme == "blob" || url.toString() == "about:blank") return null
                val allowed = if (request.isForMainFrame) allowedPage(url.toString())
                    else origin in origins && PanelEndpoints.allowsResource(origin, url.toString())
                if (!allowed && !request.isForMainFrame && url.path.orEmpty().startsWith("/api/v1/") &&
                    apiMismatchNotified.compareAndSet(false, true)) {
                    // Report an unconfigured API, but never trust a page-provided host or expose a token.
                    view?.post {
                        if (!destroyed && !isFinishing && browser.isCurrent()) {
                            android.widget.Toast.makeText(this@V2BoardActivity, DesignR.string.panel_api_origin_mismatch,
                                android.widget.Toast.LENGTH_LONG).show()
                        }
                    }
                }
                return if (allowed) null
                    else WebResourceResponse("text/plain", "UTF-8", 403, "Blocked", emptyMap(),
                        ByteArrayInputStream(byteArrayOf()))
            }
            override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) {
                loginGate.invalidate()
                currentPage = null
                navigationFailed = !allowedPage(url)
                if (navigationFailed) { view?.stopLoading(); design.showLoadError(); return }
                lastPage = url ?: target
                design.hideLoadError()
            }
            override fun onReceivedSslError(view: WebView?, handler: SslErrorHandler?, error: SslError?) {
                handler?.cancel()
                currentPage = null
                navigationFailed = true
                design.showLoadError()
            }
            override fun onReceivedError(view: WebView?, request: WebResourceRequest?, error: WebResourceError?) {
                if (request?.isForMainFrame == true) {
                    currentPage = null; navigationFailed = true; design.showLoadError()
                }
            }
            override fun onReceivedHttpError(view: WebView?, request: WebResourceRequest?, response: WebResourceResponse?) {
                // WebView does not report HTTP 4xx/5xx via onReceivedError. Never treat an
                // error document as a completed login page or hide the retry action.
                if (!destroyed && request?.isForMainFrame == true && (response?.statusCode ?: 0) >= 400) {
                    loginGate.invalidate()
                    currentPage = null
                    navigationFailed = true
                    design.showLoadError()
                }
            }
            override fun onPageFinished(view: WebView?, url: String?) {
                if (navigationFailed || destroyed || view == null || view.url != url || !allowedPage(url)) return
                currentPage = url
                if (isLoginMode && bridgeInstalled && !loginDetected) {
                    // First-party sign-in only. No fetch/XHR hooks, cookie inspection,
                    // third-party bridge, WebView credential injection, or server override.
                    view.evaluateJavascript("""
                        (() => {
                            if (window !== window.top || window.location.origin !== ${org.json.JSONObject.quote(origin)}
                                || !window.ClashPanelSession || window.__clashLoginPending) return;
                            window.__clashLoginPending = true;
                            let previous = null;
                            const check = () => {
                                if (document.hidden) return;
                                for (const key of ['__AURORA__authorization','authorization','auth_data']) {
                                    let value = localStorage.getItem(key);
                                    if (!value) continue;
                                    try { const parsed = JSON.parse(value); value = typeof parsed === 'string'
                                        ? parsed : parsed.value; } catch (_) {}
                                    if (typeof value === 'string' && value.trim()) {
                                        if (value !== previous) { previous = value; ClashPanelSession.postMessage(value); }
                                        return;
                                    }
                                }
                                if (previous !== null) {
                                    previous = null;
                                    ClashPanelSession.postMessage('');
                                }
                            };
                            let poll;
                            const resume = () => {
                                if (poll == null) { poll = setInterval(check, 2000); check(); }
                            };
                            window.addEventListener('pagehide', () => {
                                clearInterval(poll); poll = null; previous = null;
                            });
                            window.addEventListener('pageshow', resume);
                            resume();
                        })();
                    """.trimIndent(), null)
                }
            }
        }
        if (!allowedPage(target) || !PanelEndpoints.isBound(origin, apiOrigin)) design.showNoServerUrl() else if (!isolated || (isLoginMode && !bridgeAvailable)) {
            design.showWebViewUpdateRequired()
        } else {
            design.loadUrl(target)
            if (isLoginMode && requestedUrl == null && probe == null) {
                design.showToast(DesignR.string.panel_server_unreachable, ToastDuration.Long)
            }
        }
        while (isActive) {
            select<Unit> {
                design.requests.onReceive {
                    when (it) {
                        V2BoardDesign.Request.SignOut -> signOut()
                        V2BoardDesign.Request.Close -> finish()
                        V2BoardDesign.Request.Back -> if (design.canGoBack()) design.goBack() else finish()
                        V2BoardDesign.Request.Refresh -> if (isolated && browser.isCurrent() && allowedPage(lastPage)) design.loadUrl(lastPage)
                        V2BoardDesign.Request.OpenInBrowser -> if (origin in origins) {
                            if (runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(origin))) }.isFailure) {
                                design.showToast(DesignR.string.pr_panel_browser_failed, ToastDuration.Long)
                            }
                        }
                    }
                }
                events.onReceive { /* observe current lifecycle; the web session stays origin-bound */ }
            }
        }
    }

    override fun finish() {
        if (isLoginMode && !loginDetected) {
            setResult(Activity.RESULT_CANCELED)
        }
        super.finish()
    }

    override fun onDestroy() {
        destroyed = true
        if (bridgeInstalled) design?.webView?.let { WebViewCompat.removeWebMessageListener(it, "ClashPanelSession") }
        design?.destroyWebView()
        panelBrowser?.cleanupRetired()
        super.onDestroy()
    }

    companion object {
        const val EXTRA_URL = "v2board_url"
        const val EXTRA_IS_LOGIN = "v2board_is_login"
        private const val EXTRA_RELOGIN_ORIGIN = "v2board_relogin_origin"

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
            val identity = sync.session.identity()
            return if (identity.auth.isNotBlank() && identity.origin == url) {
                createIntent(context, "$url/#/stage", isLogin = false)
            } else {
                openFreshLogin(context)
            }
        }

        fun openFreshLogin(context: Context): Intent {
            val sync = V2BoardSync.getInstance(context)
            return createIntent(context, isLogin = true).apply {
                val identity = sync.session.identity()
                if (sync.session.isCurrent(identity)) putExtra(EXTRA_RELOGIN_ORIGIN, identity.origin)
            }
        }

        fun openKnowledge(context: Context): Intent {
            val url = getBaseUrl(context)
            return createIntent(context, "$url/#/stage/knowledge")
        }
    }
}
