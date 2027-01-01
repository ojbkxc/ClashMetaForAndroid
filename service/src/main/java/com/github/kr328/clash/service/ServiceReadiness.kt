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
    private var generation = 0L
    private var tunIpv6: Boolean? = null
    private var requireTunReceipt = false
    private var pendingTunReceipt = false

    data class ReadySnapshot(val owner: Any, val name: String, val tunIpv6: Boolean?, val generation: Long)

    @Synchronized fun begin(session: Any, requiresTunReceipt: Boolean = false, onBegin: () -> Unit): Boolean {
        if (owner != null) return false
        onBegin()
        owner = session
        stopping = false
        profile = null
        tunIpv6 = null
        requireTunReceipt = requiresTunReceipt
        pendingTunReceipt = false
        return true
    }

    @Synchronized fun tunAttached(session: Any, ipv6: Boolean) {
        if (session === owner && !stopping) {
            tunIpv6 = ipv6
            if (requireTunReceipt) pendingTunReceipt = true
        }
    }

    @Synchronized fun loaded(session: Any, name: String, emit: (first: Boolean) -> Unit) {
        if (session !== owner || stopping) return
        // Rust must have a fresh, same-owner attach receipt before publishing.
        // IPv6=false is a valid receipt; null means no confirmed attach.
        if (requireTunReceipt && (!pendingTunReceipt || tunIpv6 == null)) {
            profile = null
            tunIpv6 = null
            pendingTunReceipt = false
            error("vpn:rust:runtime")
        }
        val first = profile == null
        profile = name
        pendingTunReceipt = false
        generation++
        emit(first)
    }

    /** A load failure may have changed native routing. Keep the owner, but
     * withhold readiness until that same live owner confirms a successful load. */
    @Synchronized fun invalidateProfile(session: Any, onInvalidated: () -> Unit = {}) {
        if (session === owner) {
            profile = null
            if (requireTunReceipt) {
                tunIpv6 = null
                pendingTunReceipt = false
            }
            onInvalidated()
        }
    }

    @Synchronized fun quiesce(session: Any, onQuiesce: () -> Unit = {}): Boolean {
        if (session !== owner) return false
        stopping = true
        profile = null
        tunIpv6 = null
        pendingTunReceipt = false
        onQuiesce()
        return true
    }

    @Synchronized fun end(session: Any, onEnd: () -> Unit): Boolean {
        if (session !== owner) return false
        owner = null
        profile = null
        tunIpv6 = null
        pendingTunReceipt = false
        requireTunReceipt = false
        onEnd()
        return true
    }

    // Snapshot the actual ready owner and profile together, not a saved start preference.
    @Synchronized fun readySession(): Pair<Any, String>? {
        val session = owner ?: return null
        val name = profile ?: return null
        return session to name
    }

    @Synchronized fun readySnapshot(): ReadySnapshot? {
        val session = owner ?: return null
        val name = profile ?: return null
        return ReadySnapshot(session, name, tunIpv6, generation)
    }

    @Synchronized fun hasOwner(): Boolean = owner != null

    @Synchronized fun currentProfile(): String? = profile
}
