package com.github.kr328.clash.design

import android.annotation.SuppressLint
import android.content.Context
import android.content.DialogInterface
import android.view.View
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import com.github.kr328.clash.design.databinding.DesignV2boardWebviewBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.root

class V2BoardDesign(context: Context, configureProfile: (WebView) -> Boolean) : Design<V2BoardDesign.Request>(context) {
    sealed class Request {
        object Close : Request()
        object Back : Request()
        object SignOut : Request()
        object Refresh : Request()
        object OpenInBrowser : Request()
        object NativeLogin : Request()
    }

    private val binding = DesignV2boardWebviewBinding
        .inflate(context.layoutInflater, context.root, false)

    private val titleView: android.widget.TextView? =
        binding.root.findViewById(R.id.activity_bar_title_view)

    override val root: View
        get() = binding.root

    private var embeddedWebView: WebView? = null
    private var embeddedWebViewReady = false

    val hasWebView: Boolean
        get() = embeddedWebView != null

    val webViewOrNull: WebView?
        get() = embeddedWebView

    // Only callers that have verified hasWebView may use this accessor.
    val webView: WebView
        get() = checkNotNull(embeddedWebView) { "Account WebView unavailable" }

    var webViewClient: WebViewClient?
        get() = if (embeddedWebViewReady) embeddedWebView?.webViewClient else null
        set(value) {
            if (embeddedWebViewReady) embeddedWebView?.webViewClient = value ?: WebViewClient()
        }

    private var signOutAvailable = false
    private var refreshAvailable = true
    // Once embedded browsing was declined, late page callbacks must not
    // replace the explicit fallback with a generic page error or show the WebView.
    private var compatibilityFallbackActive = false
    private var nativeLoginAvailable = false
    private var nativeLoginRequestPending = false

    private fun updateMenuVisibility() {
        binding.btnPanelMore.visibility = if (signOutAvailable || refreshAvailable) View.VISIBLE else View.GONE
    }

    init {
        binding.self = this

        binding.activityBarLayout.applyFrom(context)
        // Limit only native empty/error messages, never the remote account WebView.
        binding.emptyView.limitReadableWidth()
        binding.errorView.limitReadableWidth()

        binding.btnPanelMore.setOnClickListener { anchor ->
            androidx.appcompat.widget.PopupMenu(context, anchor).apply {
                if (refreshAvailable) menu.add(R.string.refresh).setOnMenuItemClickListener {
                    requests.trySend(Request.Refresh)
                    true
                }
                if (signOutAvailable) menu.add(R.string.panel_sign_out_this_app).setOnMenuItemClickListener {
                    com.google.android.material.dialog.MaterialAlertDialogBuilder(context)
                        .setTitle(R.string.panel_sign_out_this_app)
                        .setMessage(R.string.ph_sign_out_confirm)
                        .setNegativeButton(R.string.cancel, null)
                        .setPositiveButton(R.string.panel_sign_out_this_app) { _, _ ->
                            requests.trySend(Request.SignOut)
                        }.show().getButton(DialogInterface.BUTTON_POSITIVE)
                        ?.setTextColor(context.resolveThemedColor(R.attr.colorStatusError))
                    true
                }
            }.show()
        }
        binding.btnPanelReturn.setOnClickListener { requests.trySend(Request.Close) }

        binding.btnOpenInBrowser.setOnClickListener {
            requests.trySend(Request.OpenInBrowser)
        }

        binding.btnRetry.setOnClickListener {
            // Keep the error visible until an allowed navigation actually starts.
            if (refreshAvailable) requests.trySend(Request.Refresh)
        }
        binding.btnNativeLogin.setOnClickListener {
            if (compatibilityFallbackActive && nativeLoginAvailable && !nativeLoginRequestPending) {
                nativeLoginRequestPending = true
                binding.btnNativeLogin.isEnabled = false
                if (requests.trySend(Request.NativeLogin).isFailure) finishNativeLoginRequest()
            }
        }
        binding.btnErrorBrowser.setOnClickListener { requests.trySend(Request.OpenInBrowser) }
        binding.btnErrorBrowserPrimary.setOnClickListener { requests.trySend(Request.OpenInBrowser) }

        androidx.core.view.ViewCompat.setOnApplyWindowInsetsListener(binding.scrollRoot) { v, ins ->
            val bottom = ins.getInsets(
                androidx.core.view.WindowInsetsCompat.Type.systemBars() or
                    androidx.core.view.WindowInsetsCompat.Type.ime()
            ).bottom
            v.setPadding(v.paddingLeft, v.paddingTop, v.paddingRight, bottom)
            ins
        }

        // Inflating a WebView XML tag would fail before the native recovery
        // UI could appear on a device with a missing/broken WebView provider.
        // Keep the layout independent of that provider and treat construction
        // and private-profile attachment failures as unavailable.
        embeddedWebView = createEmbeddedWebView(configureProfile)
    }

    private fun createEmbeddedWebView(configureProfile: (WebView) -> Boolean): WebView? {
        var created: WebView? = null
        try {
            WebView.setWebContentsDebuggingEnabled(false)
            val view = WebView(context)
            created = view
            // Profile selection must precede all page loads and WebView settings.
            // When declined, keep the never-navigated view only for disposal and
            // capability status. Do not attach it, enable JS, or allow navigation.
            view.isSaveEnabled = false
            if (!configureProfile(view)) return view
            view.setBackgroundColor(android.graphics.Color.TRANSPARENT)

            view.settings.apply {
                @SuppressLint("SetJavaScriptEnabled")
                javaScriptEnabled = true
                domStorageEnabled = true
                databaseEnabled = true
                allowFileAccess = false
                allowContentAccess = false
                setSupportZoom(true)
                builtInZoomControls = true
                displayZoomControls = false
                loadWithOverviewMode = true
                useWideViewPort = true
                cacheMode = android.webkit.WebSettings.LOAD_DEFAULT
                mixedContentMode = android.webkit.WebSettings.MIXED_CONTENT_NEVER_ALLOW
                if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
                    isAlgorithmicDarkeningAllowed = true
                }
                // 配置 localStorage 和数据库的持久化路径
                // 注意：AppCache 相关 API 已废弃，localStorage 通过 domStorageEnabled=true 自动启用
                @Suppress("DEPRECATION")
                if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.R) {
                    val databasePath = context.applicationContext.getDir("v2board_webview", Context.MODE_PRIVATE).absolutePath
                    setDatabasePath(databasePath)
                }
            }

            view.webChromeClient = object : WebChromeClient() {
                override fun onProgressChanged(view: WebView?, newProgress: Int) {
                    if (binding.errorView.visibility == View.VISIBLE || binding.emptyView.visibility == View.VISIBLE) return
                    binding.progressBar.progress = newProgress
                    binding.progressBar.visibility =
                        if (newProgress in 0..99) View.VISIBLE else View.GONE
                }

                override fun onReceivedTitle(view: WebView?, title: String?) {
                    if (compatibilityFallbackActive) return
                    if (!title.isNullOrBlank() && title != "about:blank") {
                        titleView?.text = title
                    }
                }
            }

            // Remote content cannot launch arbitrary native intents or downloads.
            view.setDownloadListener { _, _, _, _, _ -> }

            binding.webViewContainer.addView(view, FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT))
            embeddedWebViewReady = true
            return view
        } catch (_: RuntimeException) {
            created?.let(::disposeWebView)
        } catch (_: LinkageError) {
            created?.let(::disposeWebView)
        }
        return null
    }

    fun setSignOutVisible(visible: Boolean) {
        signOutAvailable = visible
        updateMenuVisibility()
    }

    fun loadUrl(url: String) {
        if (embeddedWebViewReady && !compatibilityFallbackActive && refreshAvailable) embeddedWebView?.loadUrl(url)
    }

    fun canGoBack(): Boolean = embeddedWebViewReady && !compatibilityFallbackActive && embeddedWebView?.canGoBack() == true

    fun goBack() {
        if (embeddedWebViewReady && !compatibilityFallbackActive) embeddedWebView?.goBack()
    }

    fun reload() {
        if (embeddedWebViewReady && !compatibilityFallbackActive && refreshAvailable) embeddedWebView?.reload()
    }

    fun getCurrentUrl(): String {
        return if (embeddedWebViewReady) embeddedWebView?.url.orEmpty() else ""
    }

    fun showNoServerUrl() {
        compatibilityFallbackActive = false
        nativeLoginAvailable = false
        finishNativeLoginRequest()
        binding.btnNativeLogin.visibility = View.GONE
        binding.compatibilityHint.visibility = View.GONE
        binding.webViewContainer.visibility = View.GONE
        refreshAvailable = false
        updateMenuVisibility()
        binding.progressBar.visibility = View.GONE
        binding.btnOpenInBrowser.visibility = View.GONE
        binding.errorView.visibility = View.GONE
        binding.emptyView.visibility = View.VISIBLE
    }

    /**
     * A capability or isolation failure is not a network or credential error.
     * Offer a native account entry only when the Activity has authorized that
     * fallback for its bound login flow. No credential is collected here.
     */
    fun showWebViewCompatibilityFallback(initializationFailed: Boolean, allowNativeLogin: Boolean) {
        compatibilityFallbackActive = true
        nativeLoginAvailable = allowNativeLogin
        refreshAvailable = false
        updateMenuVisibility()
        // Never load the default/non-private WebView instead of the fallback.
        embeddedWebView?.let { view -> runCatching { view.stopLoading() } }
        binding.webViewContainer.visibility = View.GONE
        binding.progressBar.visibility = View.GONE
        binding.emptyView.visibility = View.GONE
        binding.errorView.visibility = View.VISIBLE

        binding.errorTitle.setText(if (initializationFailed)
            R.string.panel_web_compat_init_title else R.string.panel_web_compat_unsupported_title)
        binding.errorMessage.setText(if (initializationFailed)
            R.string.panel_web_compat_init_message else R.string.panel_web_compat_unsupported_message)

        binding.btnRetry.visibility = View.GONE
        binding.btnNativeLogin.visibility = if (allowNativeLogin) View.VISIBLE else View.GONE
        binding.btnNativeLogin.isEnabled = allowNativeLogin && !nativeLoginRequestPending
        binding.btnErrorBrowser.visibility = if (allowNativeLogin) View.VISIBLE else View.GONE
        binding.btnErrorBrowserPrimary.visibility = if (allowNativeLogin) View.GONE else View.VISIBLE
        binding.compatibilityHint.setText(if (initializationFailed)
            R.string.panel_web_compat_browser_hint else R.string.panel_web_compat_browser_update_hint)
        binding.compatibilityHint.visibility = View.VISIBLE
    }

    /** Release the UI-side single request when the native dialog closes. */
    fun finishNativeLoginRequest() {
        nativeLoginRequestPending = false
        binding.btnNativeLogin.isEnabled = compatibilityFallbackActive && nativeLoginAvailable
    }

    // Keep the former browser-only fallback available without presenting
    // a mandatory WebView update that the app cannot enforce.
    fun showWebViewUpdateRequired() =
        showWebViewCompatibilityFallback(initializationFailed = false, allowNativeLogin = false)

    fun showLoadError() {
        if (compatibilityFallbackActive) return
        nativeLoginAvailable = false
        finishNativeLoginRequest()
        binding.btnNativeLogin.visibility = View.GONE
        binding.compatibilityHint.visibility = View.GONE
        binding.webViewContainer.visibility = View.GONE
        binding.emptyView.visibility = View.GONE
        binding.progressBar.visibility = View.GONE
        binding.errorTitle.setText(R.string.v2board_load_error_title)
        binding.errorMessage.setText(R.string.v2board_load_error_hint)
        binding.btnRetry.visibility = if (refreshAvailable) View.VISIBLE else View.GONE
        binding.btnErrorBrowser.visibility = if (refreshAvailable) View.VISIBLE else View.GONE
        binding.btnErrorBrowserPrimary.visibility = if (refreshAvailable) View.GONE else View.VISIBLE
        binding.errorView.visibility = View.VISIBLE
    }

    fun hideLoadError() {
        if (compatibilityFallbackActive) return
        binding.errorView.visibility = View.GONE
        if (binding.emptyView.visibility != View.VISIBLE) {
            binding.webViewContainer.visibility = View.VISIBLE
        }
    }

    fun destroyWebView() {
        val view = embeddedWebView ?: return
        embeddedWebView = null
        embeddedWebViewReady = false
        disposeWebView(view)
    }

    private fun disposeWebView(view: WebView) {
        // Cleanup is best effort even when initialization partially failed.
        runCatching { view.stopLoading() }
        runCatching { view.webChromeClient = null }
        runCatching { view.webViewClient = WebViewClient() }
        runCatching { (view.parent as? android.view.ViewGroup)?.removeView(view) }
        runCatching { view.destroy() }
    }
}
