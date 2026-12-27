package com.github.kr328.clash.design

import android.annotation.SuppressLint
import android.content.Context
import android.view.View
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import com.github.kr328.clash.design.databinding.DesignV2boardWebviewBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

class V2BoardDesign(context: Context, configureProfile: (WebView) -> Unit) : Design<V2BoardDesign.Request>(context) {
    sealed class Request {
        object Close : Request()
        object Back : Request()
        object SignOut : Request()
        object Refresh : Request()
        object OpenInBrowser : Request()
    }

    private val binding = DesignV2boardWebviewBinding
        .inflate(context.layoutInflater, context.root, false)

    private val titleView: android.widget.TextView? =
        binding.root.findViewById(R.id.activity_bar_title_view)

    override val root: View
        get() = binding.root

    val webView: WebView
        get() = binding.webView

    var webViewClient: WebViewClient?
        get() = binding.webView.webViewClient
        set(value) {
            binding.webView.webViewClient = value ?: WebViewClient()
        }

    init {
        configureProfile(binding.webView)
        binding.self = this

        binding.activityBarLayout.applyFrom(context)

        binding.btnSignOut.setOnClickListener { requests.trySend(Request.SignOut) }

        binding.btnRefresh.setOnClickListener {
            requests.trySend(Request.Refresh)
        }

        binding.btnOpenInBrowser.setOnClickListener {
            requests.trySend(Request.OpenInBrowser)
        }

        binding.btnRetry.setOnClickListener {
            hideLoadError()
            requests.trySend(Request.Refresh)
        }

        binding.webView.setBackgroundColor(android.graphics.Color.TRANSPARENT)

        binding.webView.settings.apply {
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

        androidx.core.view.ViewCompat.setOnApplyWindowInsetsListener(binding.scrollRoot) { v, ins ->
            val bottom = ins.getInsets(
                androidx.core.view.WindowInsetsCompat.Type.systemBars() or
                    androidx.core.view.WindowInsetsCompat.Type.ime()
            ).bottom
            v.setPadding(v.paddingLeft, v.paddingTop, v.paddingRight, bottom)
            ins
        }
        
        binding.webView.webChromeClient = object : WebChromeClient() {
            override fun onProgressChanged(view: WebView?, newProgress: Int) {
                if (binding.errorView.visibility == View.VISIBLE) return
                binding.progressBar.progress = newProgress
                binding.progressBar.visibility =
                    if (newProgress in 0..99) View.VISIBLE else View.GONE
            }

            override fun onReceivedTitle(view: WebView?, title: String?) {
                if (!title.isNullOrBlank() && title != "about:blank") {
                    titleView?.text = title
                }
            }
        }

        // Remote content cannot launch arbitrary native intents or downloads.
        binding.webView.setDownloadListener { _, _, _, _, _ -> }
    }

    fun setSignOutVisible(visible: Boolean) { binding.btnSignOut.visibility = if (visible) View.VISIBLE else View.GONE }

    fun loadUrl(url: String) {
        binding.webView.loadUrl(url)
    }

    fun canGoBack(): Boolean = binding.webView.canGoBack()

    fun goBack() {
        binding.webView.goBack()
    }

    fun reload() {
        binding.webView.reload()
    }

    fun getCurrentUrl(): String {
        return binding.webView.url ?: ""
    }

    fun showNoServerUrl() {
        binding.webView.visibility = View.GONE
        binding.btnRefresh.visibility = View.GONE
        binding.btnOpenInBrowser.visibility = View.GONE
        binding.errorView.visibility = View.GONE
        binding.emptyView.visibility = View.VISIBLE
    }

    fun showWebViewUpdateRequired() {
        showLoadError()
        binding.errorMessage.setText(R.string.panel_webview_update_required)
        binding.btnRetry.visibility = View.GONE
    }

    fun showLoadError() {
        binding.webView.visibility = View.GONE
        binding.emptyView.visibility = View.GONE
        binding.progressBar.visibility = View.GONE
        binding.errorMessage.setText(R.string.v2board_load_error_hint)
        binding.errorView.visibility = View.VISIBLE
    }

    fun hideLoadError() {
        binding.errorView.visibility = View.GONE
        if (binding.emptyView.visibility != View.VISIBLE) {
            binding.webView.visibility = View.VISIBLE
        }
    }

    fun destroyWebView() {
        val view = binding.webView
        view.stopLoading()
        view.webChromeClient = null
        view.webViewClient = WebViewClient()
        (view.parent as? android.view.ViewGroup)?.removeView(view)
        view.destroy()
    }
}
