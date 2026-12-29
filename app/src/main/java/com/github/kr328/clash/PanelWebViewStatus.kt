package com.github.kr328.clash

/** Fixed, secret-free reason for refusing an embedded panel. */
internal enum class PanelWebViewStatus(val code: Int) {
    NOT_ATTACHED(0),
    READY(1),
    UNBOUND_PAIR(2),
    MULTI_PROFILE_UNSUPPORTED(3),
    WEB_MESSAGE_LISTENER_UNSUPPORTED(4),
    ISOLATION_STORAGE_FAILED(5),
    ISOLATION_INITIALIZATION_FAILED(6),
    BRIDGE_INITIALIZATION_FAILED(7),
    WEBVIEW_UNAVAILABLE(8),
}

/** Policy separates browser capabilities from disk and profile initialization.
 * A newly allocated jar must not become an active account jar until isolation
 * has been configured successfully and the activation has been committed.
 */
internal object PanelIsolationInitializer {
    data class Result(val status: PanelWebViewStatus, val profile: String? = null)

    fun attach(
        bound: Boolean,
        supportsProfile: () -> Boolean,
        prepareStorage: () -> Boolean,
        savedProfile: () -> String?,
        allocateProfile: () -> String,
        configureProfile: (String) -> Unit,
        persistProfile: (String) -> Boolean,
        retireUncommitted: (String) -> Unit,
    ): Result {
        if (!bound) return Result(PanelWebViewStatus.UNBOUND_PAIR)
        val compatible = try { supportsProfile() } catch (_: Exception) {
            return Result(PanelWebViewStatus.ISOLATION_INITIALIZATION_FAILED)
        }
        if (!compatible) return Result(PanelWebViewStatus.MULTI_PROFILE_UNSUPPORTED)

        val saved = try {
            if (!prepareStorage()) return Result(PanelWebViewStatus.ISOLATION_STORAGE_FAILED)
            savedProfile()
        } catch (_: Exception) {
            return Result(PanelWebViewStatus.ISOLATION_STORAGE_FAILED)
        }
        val profile = saved ?: try { allocateProfile() } catch (_: Exception) {
            return Result(PanelWebViewStatus.ISOLATION_INITIALIZATION_FAILED)
        }
        try {
            configureProfile(profile)
        } catch (_: Exception) {
            if (saved == null) retireBestEffort(profile, retireUncommitted)
            return Result(PanelWebViewStatus.ISOLATION_INITIALIZATION_FAILED)
        }
        if (saved == null) {
            val durable = try { persistProfile(profile) } catch (_: Exception) { false }
            if (!durable) {
                retireBestEffort(profile, retireUncommitted)
                return Result(PanelWebViewStatus.ISOLATION_STORAGE_FAILED)
            }
        }
        return Result(PanelWebViewStatus.READY, profile)
    }

    fun loginStatus(attachment: PanelWebViewStatus, supportsBridge: () -> Boolean): PanelWebViewStatus {
        if (attachment != PanelWebViewStatus.READY) return attachment
        return try {
            if (supportsBridge()) PanelWebViewStatus.READY else PanelWebViewStatus.WEB_MESSAGE_LISTENER_UNSUPPORTED
        } catch (_: Exception) {
            PanelWebViewStatus.BRIDGE_INITIALIZATION_FAILED
        }
    }

    private fun retireBestEffort(profile: String, retire: (String) -> Unit) {
        try { retire(profile) } catch (_: Exception) { }
    }
}

/** Exact-pair compare-before-retire lease, captured before native credentials
 * are sent. Null profile means no previous jar, not a wildcard. */
internal class NativeLoginBrowserSnapshot(private val scope: String, private val profile: String?) {
    fun matches(scope: String, profile: String?): Boolean = this.scope == scope && this.profile == profile
    override fun toString() = "NativeLoginBrowserSnapshot(redacted)"
}
