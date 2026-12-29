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
import androidx.lifecycle.Lifecycle
import com.github.kr328.clash.design.V2BoardDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.service.SubscriptionFailure
import com.github.kr328.clash.v2board.PanelEndpoints
import com.github.kr328.clash.v2board.PanelOrigin
import com.github.kr328.clash.v2board.SessionIdentity
import com.github.kr328.clash.v2board.V2BoardSync
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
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
    private var closing = false
    private val loginGate = PanelLoginGate()
    private var bridgeInstalled = false
    private var panelBrowser: PanelBrowserSession? = null
    private val isLoginMode: Boolean get() = intent.getBooleanExtra(EXTRA_IS_LOGIN, false)

    private fun live() = !closing && !destroyed && !isFinishing && !isDestroyed
    private fun canAuthenticate() = live() && activityStarted &&
        lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)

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
        if (!live()) return
        val apiOrigin = PanelEndpoints.apiFor(origin).orEmpty()
        val browser = PanelBrowserSession(this, origin, apiOrigin)
        panelBrowser = browser
        var isolated = false
        val design = V2BoardDesign(this) { view ->
            isolated = browser.attach(view)
            isolated
        }
        if (!design.hasWebView) isolated = false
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
        // Storage can fail after the exact browser jar was securely retired.
        // Only the same still-owned session may retry that step as completed.
        var retiredForSignOut: SessionIdentity? = null
        suspend fun signOut() {
            val identity = displayedIdentity
            val cleared = withExpectedPanelState(
                sync.session, identity, sync.session::identity,
                { live() && ownsSession() },
            ) {
                sync.session.clear {
                    retiredForSignOut == identity || browser.signOut(design.webViewOrNull, isolated).also {
                        if (it) retiredForSignOut = identity
                    }
                }
            }
            if (cleared == null || (cleared == false && retiredForSignOut != identity && isolated && !browser.isCurrent())) {
                finish()
                return
            }
            if (cleared == false) {
                design.showToast(R.string.native_panel_login_error_storage, ToastDuration.Long)
                return
            }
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
        // Do not write an unverified account, a retired session, or a late result
        // from a page/dialog we've left. Session comparison + mutation is one monitor
        // transaction, even if a second activity signs in or out concurrently.
        var accountCommitFailed = false
        fun commitVerified(
            before: SessionIdentity,
            auth: String,
            verifiedEmail: String = "",
            prepare: () -> Boolean = { true },
            eligible: () -> Boolean,
        ): SessionIdentity? {
            accountCommitFailed = false
            if (auth.isBlank() || auth.length > 16384 || auth.any { it.code < 32 || it.code == 127 }) return null
            return withExpectedPanelState(sync.session, before, sync.session::identity, {
                canAuthenticate() && !loginDetected && eligible() && origin in sync.configuredOrigins() &&
                    PanelEndpoints.isBound(origin, apiOrigin)
            }) {
                if (!sync.session.save(auth, "", verifiedEmail, origin, apiOrigin, prepare)) {
                    accountCommitFailed = true
                    return@withExpectedPanelState null
                }
                sync.session.identity().takeIf {
                    it.revision != before.revision && it.auth == auth && it.origin == origin &&
                        it.apiOrigin == apiOrigin && sync.session.isCurrent(it)
                }
            }
        }

        fun acceptLogin(identity: SessionIdentity) {
            displayedIdentity = identity
            loginDetected = true
            D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_SUCCEEDED)
            setResult(Activity.RESULT_OK)
            design.setSignOutVisible(true)
        }

        suspend fun syncSignedIn(identity: SessionIdentity, openDashboard: Boolean) {
            if (!live() || !sync.session.isCurrent(identity)) return
            design.showToast(DesignR.string.v2board_login_success_syncing, ToastDuration.Short)
            val result = sync.fetchSubscribeUrl(identity).fold(
                onSuccess = { V2BoardAutoSync.sync(this@V2BoardActivity, it, identity) },
                onFailure = { Result.failure(it) },
            )
            if (!live() || !sync.session.isCurrent(identity)) return
            if (result.isSuccess) {
                design.showToast(result.getOrNull().orEmpty(), ToastDuration.Short)
                if (openDashboard && isolated && browser.isCurrent()) design.loadUrl("$origin/#/stage")
            } else {
                design.showToast(SubscriptionFailure.message(this@V2BoardActivity, result.exceptionOrNull()), ToastDuration.Long)
            }
            // Native login only authorizes the app; it does not inject a token
            // into an unsupported browser. Return to the newly signed-in home.
            if (!openDashboard) finish()
        }

        var webViewStatus = when {
            !design.hasWebView -> PanelWebViewStatus.WEBVIEW_UNAVAILABLE
            isLoginMode -> browser.loginStatus()
            else -> browser.attachmentStatus
        }
        if (isLoginMode && origin in origins && PanelEndpoints.isBound(origin, apiOrigin) &&
            webViewStatus == PanelWebViewStatus.READY) {
            // One in-flight verification, one conflated latest candidate.
            data class Candidate(val ticket: Long, val auth: String, val before: SessionIdentity) {
                override fun toString() = "Candidate(redacted)"
            }
            val view = requireNotNull(design.webViewOrNull)
            val candidates = Channel<Candidate>(Channel.CONFLATED)
            fun eligible(ticket: Long) = canAuthenticate() && !loginDetected && loginGate.isLatest(ticket) &&
                browser.isCurrent() && allowedPage(currentPage) && allowedPage(view.url)

            try {
                WebViewCompat.addWebMessageListener(view, "ClashPanelSession", setOf(origin)) {
                    sourceView, message, sourceOrigin, mainFrame, _ ->
                    // The WebView supplies frame identity and origin. JS cannot assert either.
                    if (!canAuthenticate() || !browser.isCurrent() || !mainFrame || !allowedPage(sourceOrigin.toString()) ||
                        !allowedPage(currentPage) || !allowedPage(sourceView.url) || loginDetected ||
                        sourceView !== view || message.type != androidx.webkit.WebMessageCompat.TYPE_STRING) return@addWebMessageListener
                    if (message.data == "") {
                        loginGate.invalidate()
                        return@addWebMessageListener
                    }
                    val auth = message.data?.takeIf { it.isNotBlank() && it.length <= 16384 &&
                        it.none { c -> c.code < 32 || c.code == 127 } } ?: return@addWebMessageListener
                    // A window that predates a different account sign-in must
                    // not claim the newly active identity to overwrite it.
                    val before = displayedIdentity
                    if (sync.session.identity() != before) return@addWebMessageListener
                    candidates.trySend(Candidate(loginGate.next(), auth, before))
                }
                bridgeInstalled = true
            } catch (_: RuntimeException) {
                // A half-installed listener is never used. The isolated view
                // remains unloaded and credential acquisition moves to the
                // explicit native action or external browser.
                loginGate.invalidate()
                candidates.close()
                runCatching { WebViewCompat.removeWebMessageListener(view, "ClashPanelSession") }
                webViewStatus = PanelWebViewStatus.BRIDGE_INITIALIZATION_FAILED
            }

            if (bridgeInstalled) launch {
                for (candidate in candidates) {
                    val (ticket, auth, before) = candidate
                    if (!eligible(ticket) || sync.session.identity() != before) continue
                    D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_STARTED)
                    val checked = sync.verifyLogin(origin, apiOrigin, auth)
                    currentCoroutineContext().ensureActive()
                    if (!eligible(ticket) || sync.session.identity() != before) continue
                    if (checked.isFailure) {
                        D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_FAILED, D.Level.WARNING)
                        design.showToast(SubscriptionFailure.message(this@V2BoardActivity, checked.exceptionOrNull()), ToastDuration.Long)
                        continue
                    }
                    val identity = commitVerified(before, auth) { eligible(ticket) }
                    if (identity == null) {
                        if (accountCommitFailed) design.showToast(R.string.native_panel_login_error_storage, ToastDuration.Long)
                        continue
                    }
                    acceptLogin(identity)
                    syncSignedIn(identity, openDashboard = true)
                }
            }
        }
        D.record(D.Source.ACCOUNT, D.Event.ACCOUNT_WEBVIEW_STATUS,
            if (webViewStatus == PanelWebViewStatus.READY) D.Level.INFO else D.Level.WARNING,
            webViewStatus.code)
        val pairAllowed = allowedPage(target) && PanelEndpoints.isBound(origin, apiOrigin)
        val nativeLoginAvailable = pairAllowed && isLoginMode && webViewStatus != PanelWebViewStatus.READY
        suspend fun nativeLogin() {
            // Revalidate at the actual request, never launch a password prompt
            // just because a WebView failed or any page requested it.
            if (!nativeLoginAvailable || !canAuthenticate() || loginDetected ||
                origin !in sync.configuredOrigins() || !PanelEndpoints.isBound(origin, apiOrigin)) return
            val before = displayedIdentity
            if (sync.session.identity() != before) { finish(); return }

            val completed = showNativePanelLogin(this@V2BoardActivity) { email, password ->
                val ticket = loginGate.next()
                fun eligible() = canAuthenticate() && loginGate.isLatest(ticket) && !loginDetected &&
                    sync.session.identity() == before
                if (!eligible()) return@showNativePanelLogin Result.failure(IllegalStateException("Account changed"))
                val jar = browser.nativeLoginBrowserSnapshot() ?: run {
                    D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_FAILED, D.Level.WARNING)
                    return@showNativePanelLogin Result.failure(IllegalStateException("subscription:storage"))
                }
                D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_STARTED)
                val checked = sync.nativeLogin(origin, apiOrigin, email, password)
                currentCoroutineContext().ensureActive()
                if (!eligible()) return@showNativePanelLogin Result.failure(IllegalStateException("Account changed"))
                val auth = checked.getOrElse {
                    D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_FAILED, D.Level.WARNING)
                    return@showNativePanelLogin Result.failure(it)
                }
                // Native credentials never enter the WebView. Retire only the
                // exact pair's old cookie jar, while the session CAS still holds,
                // so a later browser cannot silently show a previous account.
                var retirementFailed = false
                val identity = commitVerified(before, auth, verifiedEmail = email.trim(), prepare = {
                    browser.retireForNativeLogin(jar, design.webViewOrNull, isolated).also {
                        retirementFailed = !it
                    }
                }) { eligible() }
                if (identity == null) {
                    D.record(D.Source.ACCOUNT, D.Event.SIGN_IN_FAILED, D.Level.WARNING)
                    return@showNativePanelLogin Result.failure(IllegalStateException(
                        if (retirementFailed || accountCommitFailed) "subscription:storage" else "Account changed"))
                }
                acceptLogin(identity)
                Result.success(Unit)
            }
            loginGate.invalidate()
            if (completed && loginDetected && live()) {
                syncSignedIn(displayedIdentity, openDashboard = false)
            }
        }

        if (webViewStatus == PanelWebViewStatus.READY && isolated &&
            (!isLoginMode || bridgeInstalled)) design.webViewClient = object : WebViewClient() {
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
                // A retired or superseded browser window must not display a
                // prior account, even if it was still alive at native login.
                if (!live() || !browser.isCurrent() || sync.session.identity() != displayedIdentity) {
                    navigationFailed = true
                    view?.stopLoading()
                    if (live()) finish()
                    return
                }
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
                            document.addEventListener('visibilitychange', () => {
                                if (document.hidden) previous = null;
                                else check();
                            });
                            resume();
                        })();
                    """.trimIndent(), null)
                }
            }
        }
        if (!pairAllowed) {
            design.showNoServerUrl()
        } else if (webViewStatus != PanelWebViewStatus.READY || !isolated || (isLoginMode && !bridgeInstalled)) {
            val initializationFailed = webViewStatus !in setOf(
                PanelWebViewStatus.MULTI_PROFILE_UNSUPPORTED, PanelWebViewStatus.WEB_MESSAGE_LISTENER_UNSUPPORTED,
            )
            design.showWebViewCompatibilityFallback(initializationFailed, nativeLoginAvailable)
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
                        V2BoardDesign.Request.Refresh -> if (webViewStatus == PanelWebViewStatus.READY &&
                            isolated && browser.isCurrent() && allowedPage(lastPage)) design.loadUrl(lastPage)
                        V2BoardDesign.Request.NativeLogin -> try {
                            nativeLogin()
                        } finally {
                            design.finishNativeLoginRequest()
                        }
                        V2BoardDesign.Request.OpenInBrowser -> if (origin in origins) {
                            if (runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(origin))) }.isFailure) {
                                design.showToast(DesignR.string.pr_panel_browser_failed, ToastDuration.Long)
                            }
                        }
                    }
                }
                events.onReceive {
                    if (it == Event.ActivityStart && (sync.session.identity() != displayedIdentity ||
                            (webViewStatus == PanelWebViewStatus.READY && isolated && !browser.isCurrent()))) {
                        // Another screen completed a login/logout or retired
                        // this jar while we were away. Open a fresh account
                        // screen instead of displaying stale account content.
                        finish()
                    }
                }
            }
        }
    }

    override fun onStop() {
        // A result arriving after backgrounding must not authorize a session.
        loginGate.invalidate()
        super.onStop()
    }

    override fun finish() {
        closing = true // BaseActivity defers the framework finish call.
        loginGate.invalidate()
        if (isLoginMode && !loginDetected) {
            setResult(Activity.RESULT_CANCELED)
        }
        super.finish()
    }

    override fun onDestroy() {
        destroyed = true
        loginGate.invalidate()
        if (bridgeInstalled) design?.webViewOrNull?.let {
            runCatching { WebViewCompat.removeWebMessageListener(it, "ClashPanelSession") }
        }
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
