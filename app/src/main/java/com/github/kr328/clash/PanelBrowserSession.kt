package com.github.kr328.clash

import android.content.Context
import android.webkit.WebView
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.github.kr328.clash.v2board.PanelEndpoints
import java.util.UUID

/** A private cookie, storage and service-worker jar for this exact first-party frontend/API pair. */
internal class PanelBrowserSession(context: Context, private val origin: String, private val apiOrigin: String) {
    private val prefs = context.getSharedPreferences("panel_browser_profiles", Context.MODE_PRIVATE)
    private var current = ""
    private val scopeKey = if (origin == apiOrigin) "active:$origin" else "active:$origin|$apiOrigin"

    fun attach(view: WebView): Boolean {
        if (!PanelEndpoints.isBound(origin, apiOrigin) || !WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) return false
        cleanupRetired()
        val key = scopeKey
        // A changed API pair cannot reuse a previous browser jar or stored web authorization.
        val obsolete = prefs.all.keys.filter {
            it != key && (it == "active:$origin" || it.startsWith("active:$origin|"))
        }
        if (obsolete.isNotEmpty()) {
            val edit = prefs.edit()
            obsolete.forEach { stale ->
                prefs.getString(stale, null)?.let { edit.putBoolean("retired:$it", true) }
                edit.remove(stale)
            }
            if (!edit.commit()) return false
            cleanupRetired()
        }
        val saved = prefs.getString(key, null)
        current = saved ?: ("clash-panel-" + UUID.randomUUID())
        if (saved == null && !prefs.edit().putString(key, current).commit()) return false
        WebViewCompat.setProfile(view, current)
        WebViewCompat.getProfile(view).cookieManager.setAcceptThirdPartyCookies(view, false)
        return true
    }

    fun isCurrent(): Boolean = current.isNotEmpty() && prefs.getString(scopeKey, null) == current

    fun signOut(view: WebView, isolated: Boolean): Boolean {
        val active = prefs.getString(scopeKey, null) ?: return !isolated
        if (isolated && active != current) return false
        // Rotate the durable profile name before closing any view. Another window cannot
        // accept a message or reopen this cookie jar after sign-out or a process restart.
        if (!prefs.edit().remove(scopeKey).putBoolean("retired:$active", true).commit()) return false
        if (!isolated) return true // Retire an old jar even if WebView was downgraded.
        val profile = WebViewCompat.getProfile(view)
        profile.cookieManager.removeAllCookies(null) // private profile only, including HttpOnly/path cookies
        profile.webStorage.deleteAllData()
        return true
    }

    fun cleanupRetired() {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) return
        val store = ProfileStore.getInstance()
        for (key in prefs.all.keys.filter { it.startsWith("retired:clash-panel-") }) {
            val name = key.removePrefix("retired:")
            try {
                // A second WebView may still own the retired profile. Retry on close or next startup.
                store.deleteProfile(name)
                prefs.edit().remove(key).apply()
            } catch (_: IllegalStateException) { }
        }
    }
}
