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

    // The release is global metadata, not specific to the selected node.
    // A new ready path should bypass a cached failure, not a fresh success.
    fun reuseMetadata(now: Long, started: Long, manual: Boolean, retryFailedMetadata: Boolean): Boolean =
        (checkedAt?.let { it >= started } == true && (!retryFailedMetadata || release != null)) ||
            (!manual && fresh(now) && (!retryFailedMetadata || release != null))

    // A user who deferred while offline has a new installation opportunity
    // on a confirmed VPN path; reconsider the same verified release without
    // forcing another HTTP request.
    fun reconsiderDeferredOnReadyPath(): StartupUpdateGate =
        if (deferredRelease != null) copy(deferredRelease = null) else this

    // A visible, already running VPN may retry after the cache expires or when
    // an earlier check happened before VPN readiness. Never use this to start a VPN.
    fun foregroundCheckDue(now: Long, connected: Boolean, checkedWithVpn: Boolean,
                           nextAttempt: Long): Boolean =
        connected && now >= nextAttempt && (!checkedWithVpn || !fresh(now))

    fun requiresUpdate(version: String, code: Int): Boolean =
        release?.isNewerThan(version, code) == true && release != deferredRelease

    fun requiresUpdateFor(candidate: ReleasePolicy.Release, version: String, code: Int): Boolean =
        release == candidate && requiresUpdate(version, code)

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
internal class StartupConnectionClaim(allowed: Boolean = true) {
    private enum class State { AVAILABLE, CLAIMED, SUPPRESSED }
    private val state = java.util.concurrent.atomic.AtomicReference(
        if (allowed) State.AVAILABLE else State.SUPPRESSED,
    )

    fun claim(): Boolean = state.compareAndSet(State.AVAILABLE, State.CLAIMED)

    fun available(): Boolean = state.get() == State.AVAILABLE

    /** Rust cold foreground launch, independent of installation age or update metadata.
     * A running owner consumes this process's auto-start opportunity. A missing
     * valid profile or a retired foreground request does not consume it. */
    fun claimCold(profileReady: Boolean, foreground: Boolean, alreadyConnected: Boolean): Boolean {
        if (alreadyConnected) {
            suppress()
            return false
        }
        return profileReady && foreground && claim()
    }

    fun canDispatch(): Boolean = state.get() == State.CLAIMED
    fun suppress() { state.set(State.SUPPRESSED) }
}

/** Main-thread ticket for the verified service/route path used by an update request.
 * The first confirmed route after a service boundary is not itself a path change. */
internal class UpdatePathGeneration {
    private data class Route(val profile: String, val mode: String, val node: String?)
    private var route: Route? = null
    var generation: Long = 0
        private set
    private var settleUntil = 0L
    private var retryReason: Int? = null

    // Service readiness, configuration and selected route broadcasts can
    // describe one transition. Cancel obsolete work immediately, then wait
    // for the same short quiet period regardless of the entry point.
    fun invalidateForRetry(now: Long, reason: Int, serviceBoundary: Boolean) {
        if (serviceBoundary) boundary() else invalidate()
        settleUntil = now + 2_000L
        val previous = retryReason
        // Prefer specific physical/route evidence over generic config load.
        fun priority(value: Int) = when (value) { 3 -> 3; 2 -> 2; 1 -> 1; else -> 0 }
        if (previous == null || priority(reason) > priority(previous)) retryReason = reason
    }

    fun settleRemaining(now: Long): Long = (settleUntil - now).coerceAtLeast(0L)

    fun takeRetryReason(now: Long): Int? {
        if (settleRemaining(now) > 0L) return null
        return retryReason.also { retryReason = null }
    }

    fun invalidate() { generation++ }
    fun boundary() {
        route = null
        invalidate()
    }
    fun observeRoute(profile: String, mode: String, node: String?): Boolean {
        val next = Route(profile, mode, node)
        val previous = route
        route = next
        return previous != null && previous != next
    }
    fun accepts(ticket: Long): Boolean = ticket == generation
}


/** Deduplicate the same visible update, never a newly published build under the same tag.
 * Do not dismiss an active install while the Android/package-flow still owns the prompt. */
internal fun shouldKeepUpdatePrompt(
    previous: ReleasePolicy.Release, next: ReleasePolicy.Release,
    previousReady: Boolean, nextReady: Boolean, installing: Boolean,
): Boolean = installing || (previous == next && (previousReady || !nextReady))
