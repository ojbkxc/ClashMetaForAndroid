package com.github.kr328.clash

/** A failed metadata lookup is not a verified update, and cannot lock out an offline user. */
internal data class StartupUpdateGate(
    val checkedAt: Long? = null,
    val release: ReleasePolicy.Release? = null,
    val deferredRelease: ReleasePolicy.Release? = null,
) {
    fun fresh(now: Long): Boolean {
        val checked = checkedAt ?: return false
        val ttl = if (release == null) 60_000L else 300_000L
        return now >= checked && now - checked < ttl
    }

    // A visible, already running VPN may retry after the cache expires or when
    // an earlier check happened before VPN readiness. Never use this to start a VPN.
    fun foregroundCheckDue(now: Long, connected: Boolean, checkedWithVpn: Boolean,
                           nextAttempt: Long): Boolean =
        connected && now >= nextAttempt && (!checkedWithVpn || !fresh(now))

    fun requiresUpdate(version: String, code: Int): Boolean =
        release?.isNewerThan(version, code) == true && release != deferredRelease

    // A cold update check must be able to acquire a proxy path first.
    fun needsStartupConnection(now: Long, version: String, code: Int): Boolean =
        !fresh(now) || requiresUpdate(version, code)

    fun allowBackgroundStart(now: Long, version: String, code: Int): Boolean =
        fresh(now) && !requiresUpdate(version, code)

    fun checked(now: Long, latest: ReleasePolicy.Release?) = StartupUpdateGate(now, latest)

    fun deferAfterInstallerFailure(candidate: ReleasePolicy.Release): StartupUpdateGate =
        if (candidate == release) copy(deferredRelease = candidate) else this
}


/** One process may bootstrap a VPN for updates once, and never after an explicit stop. */
internal class StartupConnectionClaim {
    private enum class State { AVAILABLE, CLAIMED, SUPPRESSED }
    private val state = java.util.concurrent.atomic.AtomicReference(State.AVAILABLE)

    fun claim(): Boolean = state.compareAndSet(State.AVAILABLE, State.CLAIMED)
    fun canDispatch(): Boolean = state.get() == State.CLAIMED
    fun suppress() { state.set(State.SUPPRESSED) }
}
