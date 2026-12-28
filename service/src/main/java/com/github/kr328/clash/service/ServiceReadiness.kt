package com.github.kr328.clash.service

/**
 * The service object is the owner, not its class or profile name. A losing second
 * service (e.g. proxy-only during VPN startup) must not stop the winning service.
 * Callbacks run inside the transition so a late worker cannot announce readiness
 * after the stop event. The profile module starts only after successful TUN setup.
 */
internal class ServiceReadiness {
    private var owner: Any? = null
    private var profile: String? = null
    private var stopping = false

    @Synchronized fun begin(session: Any, onBegin: () -> Unit): Boolean {
        if (owner != null) return false
        onBegin()
        owner = session
        stopping = false
        profile = null
        return true
    }

    @Synchronized fun loaded(session: Any, name: String, emit: (first: Boolean) -> Unit) {
        if (session !== owner || stopping) return
        val first = profile == null
        profile = name
        emit(first)
    }

    /** A load failure may have changed native routing. Keep the owner, but
     * withhold readiness until that same live owner confirms a successful load. */
    @Synchronized fun invalidateProfile(session: Any) {
        if (session === owner) profile = null
    }

    @Synchronized fun quiesce(session: Any, onQuiesce: () -> Unit = {}): Boolean {
        if (session !== owner) return false
        stopping = true
        profile = null
        onQuiesce()
        return true
    }

    @Synchronized fun end(session: Any, onEnd: () -> Unit): Boolean {
        if (session !== owner) return false
        owner = null
        profile = null
        onEnd()
        return true
    }

    // Snapshot the actual ready owner and profile together, not a saved start preference.
    @Synchronized fun readySession(): Pair<Any, String>? {
        val session = owner ?: return null
        val name = profile ?: return null
        return session to name
    }

    @Synchronized fun currentProfile(): String? = profile
}
