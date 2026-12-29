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
    private val prefs by lazy {
        context.getSharedPreferences("panel_browser_profiles", Context.MODE_PRIVATE)
    }
    private var current = ""
    private val scopeKey = if (origin == apiOrigin) "active:$origin" else "active:$origin|$apiOrigin"
    var attachmentStatus = PanelWebViewStatus.NOT_ATTACHED
        private set

    fun attach(view: WebView): Boolean {
        // The caller must never load the page after false, even if the platform
        // set a profile before a subsequent initialization/commit failure.
        current = ""
        val result = PanelIsolationInitializer.attach(
            bound = PanelEndpoints.isBound(origin, apiOrigin),
            supportsProfile = { WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE) },
            prepareStorage = ::prepareStorage,
            savedProfile = {
                prefs.getString(scopeKey, null)?.also {
                    check(isPrivateProfileName(it) && !prefs.getBoolean("retired:$it", false))
                }
            },
            allocateProfile = { "clash-panel-" + UUID.randomUUID() },
            configureProfile = { profileName ->
                WebViewCompat.setProfile(view, profileName)
                val profile = WebViewCompat.getProfile(view)
                check(profile.name == profileName)
                profile.cookieManager.setAcceptThirdPartyCookies(view, false)
            },
            persistProfile = { profile ->
                prefs.edit().putString(scopeKey, profile).commit()
            },
            retireUncommitted = ::retireUncommitted,
        )
        attachmentStatus = result.status
        current = result.profile.orEmpty()
        return result.status == PanelWebViewStatus.READY
    }

    fun loginStatus(): PanelWebViewStatus = PanelIsolationInitializer.loginStatus(attachmentStatus) {
        WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)
    }

    private fun prepareStorage(): Boolean {
        cleanupRetired()
        // A changed API pair cannot reuse a previous browser jar or stored web authorization.
        val obsolete = prefs.all.keys.filter {
            it != scopeKey && (it == "active:$origin" || it.startsWith("active:$origin|"))
        }
        if (obsolete.isNotEmpty()) {
            val edit = prefs.edit()
            obsolete.forEach { stale ->
                prefs.getString(stale, null)?.takeIf(::isPrivateProfileName)?.let { edit.putBoolean("retired:$it", true) }
                edit.remove(stale)
            }
            if (!edit.commit()) return false
            cleanupRetired()
        }
        return true
    }

    private fun retireUncommitted(profile: String) {
        // A commit returning false may still have changed SharedPreferences' in-memory
        // value. Remove only this unverified candidate and preserve all other jars.
        val edit = prefs.edit().putBoolean("retired:$profile", true)
        if (prefs.getString(scopeKey, null) == profile) edit.remove(scopeKey)
        edit.commit()
    }

    fun isCurrent(): Boolean = try {
        attachmentStatus == PanelWebViewStatus.READY && current.isNotEmpty() && prefs.getString(scopeKey, null) == current
    } catch (_: Exception) { false }


    fun nativeLoginBrowserSnapshot(): NativeLoginBrowserSnapshot? = try {
        if (!PanelEndpoints.isBound(origin, apiOrigin)) null
        else NativeLoginBrowserSnapshot(scopeKey, prefs.getString(scopeKey, null))
    } catch (_: Exception) { null }

    /** Native login creates no web cookies. Before committing a new native
     * account, retire the previous same-pair browser jar so a dashboard cannot
     * silently resume another user's page session. A changed lease is a conflict,
     * not authority to sign out a window opened during the login request.
     * Must run on the same main thread as attach/signOut and account ownership.
     */
    fun retireForNativeLogin(snapshot: NativeLoginBrowserSnapshot, view: WebView?, isolated: Boolean): Boolean = try {
        PanelEndpoints.isBound(origin, apiOrigin) &&
            snapshot.matches(scopeKey, prefs.getString(scopeKey, null)) && signOut(view, isolated)
    } catch (_: Exception) { false }

    fun signOut(view: WebView?, isolated: Boolean): Boolean {
        if (isolated && view == null) return false
        try {
            val active = prefs.getString(scopeKey, null) ?: return !isolated
            if (isolated && active != current) return false
            // Rotate the durable profile name before closing any view. Another window cannot
            // accept a message or reopen this cookie jar after sign-out or a process restart.
            val edit = prefs.edit().remove(scopeKey)
            if (isPrivateProfileName(active)) edit.putBoolean("retired:$active", true)
            if (!edit.commit()) return false
            current = ""
            attachmentStatus = PanelWebViewStatus.NOT_ATTACHED
            if (!isolated) return true // Retire an old jar even if WebView was downgraded.
            try {
                val profile = WebViewCompat.getProfile(requireNotNull(view))
                if (profile.name == active && isPrivateProfileName(active)) {
                    profile.cookieManager.removeAllCookies(null) // private profile only, including HttpOnly/path cookies
                    profile.webStorage.deleteAllData()
                }
            } catch (_: Exception) {
                // The durable name was already retired. Deletion is retried post-close;
                // do not strand native account state solely because WebView was downgraded.
            }
            return true
        } catch (_: Exception) { return false }
    }

    fun cleanupRetired() {
        // Best effort during attach and onDestroy; never let a stale provider
        // or busy profile crash an Activity, and never delete a shared/default jar.
        try {
            if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) return
            val store = ProfileStore.getInstance()
            for (key in prefs.all.keys.filter { it.startsWith("retired:clash-panel-") }) {
                val name = key.removePrefix("retired:")
                if (!isPrivateProfileName(name)) continue
                // Defensive guard against a stale retirement marker while an active
                // mapping (including another first-party pair) still references this jar.
                if (prefs.all.any { (k, value) -> k.startsWith("active:") && value == name }) continue
                try {
                    // A second WebView may still own the retired profile. Retry on close or next startup.
                    store.deleteProfile(name)
                    prefs.edit().remove(key).apply()
                } catch (_: Exception) { }
            }
        } catch (_: Exception) { }
    }

    private fun isPrivateProfileName(name: String): Boolean =
        name.matches(Regex("clash-panel-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"))
}
