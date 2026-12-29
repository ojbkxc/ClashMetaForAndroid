package com.github.kr328.clash.design

import android.annotation.SuppressLint
import android.content.Context
import android.content.DialogInterface
import android.view.View
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.webkit.WebViewClient
import com.github.kr328.clash.design.databinding.DesignV2boardWebviewBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.resolveThemedColor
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

    private var signOutAvailable = false
    private var refreshAvailable = true

    private fun updateMenuVisibility() {
        binding.btnPanelMore.visibility = if (signOutAvailable || refreshAvailable) View.VISIBLE else View.GONE
    }

    init {
        configureProfile(binding.webView)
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
        binding.btnErrorBrowser.setOnClickListener { requests.trySend(Request.OpenInBrowser) }
        binding.btnErrorBrowserPrimary.setOnClickListener { requests.trySend(Request.OpenInBrowser) }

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
                if (binding.errorView.visibility == View.VISIBLE || binding.emptyView.visibility == View.VISIBLE) return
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

    fun setSignOutVisible(visible: Boolean) {
        signOutAvailable = visible
        updateMenuVisibility()
    }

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
        refreshAvailable = false
        updateMenuVisibility()
        binding.progressBar.visibility = View.GONE
        binding.btnOpenInBrowser.visibility = View.GONE
        binding.errorView.visibility = View.GONE
        binding.emptyView.visibility = View.VISIBLE
    }

    fun showWebViewUpdateRequired() {
        refreshAvailable = false
        updateMenuVisibility()
        showLoadError()
        binding.errorTitle.setText(R.string.ph_panel_update_title)
        binding.errorMessage.setText(R.string.panel_webview_update_required)
        binding.btnRetry.visibility = View.GONE
        binding.btnErrorBrowser.visibility = View.GONE
        binding.btnErrorBrowserPrimary.visibility = View.VISIBLE
    }

    fun showLoadError() {
        binding.webView.visibility = View.GONE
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
