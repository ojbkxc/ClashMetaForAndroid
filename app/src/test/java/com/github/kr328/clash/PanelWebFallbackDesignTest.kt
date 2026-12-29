package com.github.kr328.clash

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.*
import org.junit.Test
import org.w3c.dom.Element

/** Host-side layout/source contracts; real provider/IME/rendering require device tests. */
class PanelWebFallbackDesignTest {
    private val root = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
        .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
    private val resources = root.resolve("design/src/main/res")
    private val android = "http://schemas.android.com/apk/res/android"
    private val source = root.resolve("design/src/main/java/com/github/kr328/clash/design/V2BoardDesign.kt").readText()

    private fun elements(path: String): List<Element> {
        val document = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
            .newDocumentBuilder().parse(resources.resolve(path))
        val nodes = document.getElementsByTagName("*")
        return (0 until nodes.length).map { nodes.item(it) as Element }
    }

    @Test fun missingProviderDoesNotParticipateInLayoutInflation() {
        val views = elements("layout/design_v2board_webview.xml")
        assertFalse(views.any { it.tagName.substringAfterLast('.') == "WebView" })
        assertEquals("FrameLayout", views.single { it.getAttributeNS(android, "id") == "@+id/web_view_container" }.tagName)
        assertTrue(source.contains("val hasWebView: Boolean"))
        assertTrue(source.contains("val webViewOrNull: WebView?"))
        val construct = source.substringAfter("private fun createEmbeddedWebView(").substringBefore("fun setSignOutVisible")
        assertTrue(construct.contains("try {"))
        assertTrue(construct.contains("val view = WebView(context)"))
        assertTrue(construct.contains("catch (_: RuntimeException)"))
        assertTrue(construct.contains("catch (_: LinkageError)"))
        val attach = construct.indexOf("if (!configureProfile(view)) return view")
        val js = construct.indexOf("javaScriptEnabled = true")
        val display = construct.indexOf("webViewContainer.addView(view")
        assertTrue(attach in 0 until js && js < display)
        assertTrue(source.contains("if (embeddedWebViewReady && !compatibilityFallbackActive && refreshAvailable) embeddedWebView?.loadUrl(url)"))
    }

    @Test fun actionsAreScrollableOnShortScreensAndHiddenUntilEligible() {
        val views = elements("layout/design_v2board_webview.xml")
        fun view(id: String) = views.single { it.getAttributeNS(android, "id") == "@+id/$id" }
        val recovery = view("error_view")
        assertEquals("ScrollView", recovery.tagName)
        assertEquals("true", recovery.getAttributeNS(android, "fillViewport"))
        for (id in listOf("btn_native_login", "btn_error_browser", "btn_error_browser_primary")) {
            val action = view(id)
            assertEquals("match_parent", action.getAttributeNS(android, "layout_width"))
            assertEquals("wrap_content", action.getAttributeNS(android, "layout_height"))
            assertEquals("false", action.getAttributeNS(android, "singleLine"))
            assertTrue(generateSequence(action.parentNode) { it.parentNode }.any { it == recovery })
        }
        val primary = view("btn_native_login")
        assertEquals("gone", primary.getAttributeNS(android, "visibility"))
        assertEquals("48dp", primary.getAttributeNS(android, "minHeight"))
        assertEquals("@style/PeripheralGptPrimary", primary.getAttribute("style"))
    }

    @Test fun compatibilityBranchDoesNotAutoSubmitOrReenablePageCallbacks() {
        assertTrue(source.contains("object NativeLogin : Request()"))
        val click = source.substringAfter("btnNativeLogin.setOnClickListener").substringBefore("binding.btnErrorBrowser.setOnClickListener")
        assertTrue(click.contains("compatibilityFallbackActive && nativeLoginAvailable && !nativeLoginRequestPending"))
        assertTrue(click.contains("nativeLoginRequestPending = true"))
        assertTrue(click.contains("requests.trySend(Request.NativeLogin)"))
        val fallback = source.substringAfter("fun showWebViewCompatibilityFallback").substringBefore("fun finishNativeLoginRequest")
        assertFalse(fallback.contains("Request.NativeLogin"))
        assertTrue(fallback.contains("btnNativeLogin.visibility = if (allowNativeLogin)"))
        assertTrue(fallback.contains("btnErrorBrowserPrimary.visibility = if (allowNativeLogin) View.GONE else View.VISIBLE"))
        assertTrue(fallback.contains("if (initializationFailed)"))
        assertTrue(source.contains("fun showLoadError() {\n        if (compatibilityFallbackActive) return"))
        assertTrue(source.contains("fun hideLoadError() {\n        if (compatibilityFallbackActive) return"))
    }

    @Test fun newCopyIsLocalizedAndUpdatesAreOptional() {
        val expected = setOf(
            "panel_web_compat_unsupported_title", "panel_web_compat_unsupported_message",
            "panel_web_compat_init_title", "panel_web_compat_init_message",
            "panel_web_compat_native_login", "panel_web_compat_browser_hint",
            "panel_web_compat_browser_update_hint"
        )
        for (locale in listOf("values", "values-zh", "values-zh-rTW", "values-zh-rHK")) {
            val translated = elements("$locale/panel_web_compat.xml").filter { it.tagName == "string" }
            assertEquals(expected, translated.map { it.getAttribute("name") }.toSet())
            assertTrue(translated.all { it.textContent.isNotBlank() })
        }
        val english = elements("values/panel_web_compat.xml").associate { it.getAttribute("name") to it.textContent }
        assertTrue(english.getValue("panel_web_compat_browser_update_hint").contains("may restore"))
        assertTrue(english.getValue("panel_web_compat_browser_hint").contains("does not link"))
        assertFalse(english.getValue("panel_web_compat_init_message").contains("update", ignoreCase = true))
    }
}
