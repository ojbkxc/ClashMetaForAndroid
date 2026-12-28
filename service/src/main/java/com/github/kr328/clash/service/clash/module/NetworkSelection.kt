package com.github.kr328.clash.service.clash.module

import java.net.Inet4Address
import java.net.InetAddress

// A renewed IPv4 lease can keep the same Android handle, gateway and DNS.
// Only a unique source on an IPv4-only default path proves replacement.
// Temporary IPv6 addresses and ambiguous/multiple sources must not reset it.
internal fun soleIpv4Source(defaults: List<InetAddress>, addresses: Sequence<InetAddress>): Inet4Address? {
    if (defaults.isEmpty() || defaults.any { it !is Inet4Address }) return null
    return addresses.filterIsInstance<Inet4Address>().singleOrNull {
        !it.isAnyLocalAddress && !it.isLoopbackAddress && !it.isLinkLocalAddress && !it.isMulticastAddress
    }
}

/** Diagnostic codes only: no network identity, addresses, operator, or assumed radio generation. */
internal fun networkTypeCode(priority: Int?): Int = when (priority) {
    0 -> 1 // Wi-Fi
    4 -> 2 // cellular (4G/5G not distinguishable here)
    1 -> 3 // Ethernet
    else -> 0
}

/**
 * Only fixed diagnostic codes leave the selection lock. Generation is local
 * identity used for deduplication and is never written to a journal.
 * State digits: 0 unknown, 1 negative (unvalidated/unblocked), 2 positive.
 */
internal data class SelectedPathDiagnostic(
    val present: Boolean,
    val generation: Long,
    val type: Int = 0,
    val validation: Int = 0,
    val blocked: Int = 0,
)

internal class SelectedPathDiagnosticPublication {
    data class Change(val presence: Int? = null, val validation: Int? = null, val blocked: Int? = null)

    private var last: SelectedPathDiagnostic? = null

    fun observe(snapshot: SelectedPathDiagnostic?): Change {
        // A superseded choice is not evidence of path loss or unknown state.
        if (snapshot == null) return Change()
        val previous = last
        last = snapshot
        val presence = if (previous?.present != snapshot.present) {
            if (snapshot.present) 1 else 0
        } else null
        if (!snapshot.present) return Change(presence)
        val newPath = previous == null || !previous.present || previous.generation != snapshot.generation ||
            previous.type != snapshot.type
        return Change(
            presence,
            if (newPath || previous?.validation != snapshot.validation) snapshot.type * 10 + snapshot.validation else null,
            if (newPath || previous?.blocked != snapshot.blocked) snapshot.type * 10 + snapshot.blocked else null,
        )
    }
}

private fun diagnosticState(known: Boolean, positive: Boolean): Int =
    when {
        !known -> 0
        positive -> 2
        else -> 1
    }

/** Tracks only observed loss/recovery publications, not inferred internet reachability. */
internal class NetworkRecoveryDiagnostics {
    private var lostAt: Long? = null
    private var hadPath = false

    fun observe(hasPath: Boolean, elapsedRealtime: Long): Int? {
        if (!hasPath) {
            if (hadPath && lostAt == null) lostAt = elapsedRealtime
            return null
        }
        hadPath = true
        val start = lostAt ?: return null
        lostAt = null
        return ((elapsedRealtime - start).coerceAtLeast(0) / 1000).coerceAtMost(999).toInt()
    }
}

/** Selection is driven by callback lifetimes, never wall time. No sensitive link details are logged. */
internal class NetworkSelection<K : Any> {
    data class Choice<K>(val network: K?, val generation: Long, val dns: List<String>, val probeEpoch: Long = generation)
    data class Observation<K>(val choice: Choice<K>, val diagnostic: SelectedPathDiagnostic?)
    data class LinkPath(
        val interfaceName: String?,
        val defaultRoutes: Set<String>,
        val nat64Prefix: String? = null,
        val soleSource: Inet4Address? = null,
    )

    private data class Candidate(
        var generation: Long,
        var priority: Int?,
        var validated: Boolean,
        var validationKnown: Boolean,
        var losing: Boolean = false,
        var dns: List<String> = emptyList(),
        var linksKnown: Boolean = true,
        var linkPath: LinkPath? = null,
        // linkPath can retain the last unique IPv4 lease through ambiguous
        // snapshots for comparison. Track the current observation separately.
        var sourceKnown: Boolean = linkPath?.soleSource != null,
        var blocked: Boolean = false,
        var blockedKnown: Boolean = false,
        var probeEpoch: Long = generation,
    ) {
        // A handle can remain VALIDATED while DHCP/radio handoff has already
        // removed its default router. Prefer a usable physical network rather
        // than publishing that handle's stale DNS. Unknown route information
        // (older callbacks) is not treated as proof of route loss.
        val hasRoutableLinks: Boolean
            get() = linksKnown && (linkPath?.defaultRoutes?.isNotEmpty() != false)
    }

    private val candidates = LinkedHashMap<K, Candidate>()
    private var generation = 0L
    // Every callback updates this snapshot while holding the same lock as
    // probe validation. Readers never scan the candidate table again.
    private var selected = Choice<K>(null, 0L, emptyList())
    private val ordering = compareBy<Map.Entry<K, Candidate>>(
        { it.value.losing }, { !it.value.validated }, { it.value.priority!! },
        { it.key != selected.network }, { it.value.generation }
    )

    @Synchronized fun available(key: K, priority: Int?, validated: Boolean, dns: List<String>, linksKnown: Boolean = true, path: LinkPath? = null, validationKnown: Boolean = true, capabilitiesKnown: Boolean = priority != null) {
        val existing = candidates[key]
        if (existing == null) {
            candidates[key] = Candidate(++generation, priority, validated, validationKnown, dns = dns.toList(), linksKnown = linksKnown, linkPath = path)
            refreshSelection()
        } else {
            // Duplicate availability from a callback is not a different physical path.
            var changed = existing.losing
            if (existing.losing) existing.probeEpoch = ++generation
            existing.losing = false
            // Legacy snapshots distinguish a missing capabilities object
            // from one that explicitly disallows this same network.
            // A known-but-ineligible transport must retire stale DNS/probes.
            if (capabilitiesKnown) {
                existing.validationKnown = validationKnown
                if (updateCapabilities(existing, priority, validated)) changed = true
            }
            // Legacy onAvailable queries capabilities and link properties
            // separately. A null capabilities snapshot must not discard a
            // separately observed route loss (or recovery). When neither
            // capabilities nor an actual link path are known, preserve DNS.
            if (linksKnown && (priority != null || path != null)) {
                if (updateLinks(existing, dns, path)) changed = true
            }
            if (changed) refreshSelection()
        }
    }

    /** A validation transition concerning the selected path, before or after
     * fallback, is returned as a bounded transport/state code for diagnostics. */
    @Synchronized fun capabilities(key: K, priority: Int?, validated: Boolean, validationKnown: Boolean = true): Int? {
        val candidate = candidates[key] ?: return null
        candidate.validationKnown = validationKnown
        val wasSelected = selected.network == key
        val oldPriority = candidate.priority
        val changedValidation = candidate.validated != validated
        if (updateCapabilities(candidate, priority, validated)) refreshSelection()
        return if (changedValidation && (wasSelected || selected.network == key))
            networkTypeCode(priority ?: oldPriority) * 10 + if (validated) 1 else 0
        else null
    }

    private fun updateCapabilities(candidate: Candidate, priority: Int?, validated: Boolean): Boolean {
        if (candidate.priority == priority && candidate.validated == validated) return false
        // If the same Android handle was temporarily disallowed and restored before
        // the consumer wakes, the former measurements/connection path are stale.
        if (candidate.priority != null && candidate.priority != priority) {
            candidate.generation = ++generation
            candidate.probeEpoch = candidate.generation
        }
        // onLosing is advisory; Android need not actually lose the handle.
        // Only a positive transition from the OS (not a timer or repeated
        // unchanged capabilities) can retire that hint. A fresh validation
        // or recovery from a disallowed transport is evidence of recovery.
        // Recovery evidence and access permission are independent callback
        // streams. Record evidence even while blocked; selection and probes
        // still exclude blocked candidates until an explicit unblock.
        if (priority != null &&
            ((!candidate.validated && validated) || candidate.priority == null)) {
            val epoch = candidate.probeEpoch
            recoverLosing(candidate)
            // A positive OS validation transition on an unchanged handle
            // is a fresh observation. Retire measurements made before it
            // (including cached failures) without closing live connections.
            if (!candidate.validated && validated && candidate.probeEpoch == epoch &&
                candidate.priority == priority) {
                candidate.probeEpoch = ++generation
            }
        }
        candidate.priority = priority
        candidate.validated = validated
        return true
    }

    @Synchronized fun dns(key: K, values: List<String>, path: LinkPath? = null) {
        val candidate = candidates[key] ?: return
        if (updateLinks(candidate, values, path)) refreshSelection()
    }

    private fun updateLinks(candidate: Candidate, values: List<String>, path: LinkPath?): Boolean {
        val previous = candidate.linkPath
        val sourceRecovered = path?.soleSource != null && !candidate.sourceKnown
        // During DHCP renewal Android can briefly report zero or two IPv4
        // addresses. Retain the last unique source for comparing a future
        // lease only while the interface, default routes and NAT64 match.
        val uncertainSource = path != null && path.soleSource == null && previous?.soleSource != null &&
            previous.copy(soleSource = null) == path
        if (path != null) candidate.sourceKnown = path.soleSource != null
        if (candidate.linksKnown && candidate.dns == values && !sourceRecovered &&
            (path == null || path == previous || uncertainSource)) return false
        // Adding a second address-family default route does not break traffic already
        // using an existing path. Replacement/removal or interface changes do.
        if (path != null && previous != null &&
            ((previous.interfaceName != null && previous.interfaceName != path.interfaceName) ||
                !path.defaultRoutes.containsAll(previous.defaultRoutes) ||
                (previous.soleSource != null && path.soleSource != null && previous.soleSource != path.soleSource) ||
                (previous.nat64Prefix != null && previous.nat64Prefix != path.nat64Prefix))) {
            candidate.generation = ++generation
            candidate.probeEpoch = candidate.generation
        } else if (candidate.linksKnown && (candidate.dns != values || sourceRecovered ||
                (previous != null && path != null && (previous.nat64Prefix != path.nat64Prefix ||
                    previous.defaultRoutes != path.defaultRoutes)))) {
            // A newly confirmed source address, new route family, DNS change
            // or NAT64 addition can make a failed probe reachable without
            // proving that established connections must be terminated.
            candidate.probeEpoch = ++generation
        }
        // A real default-route restoration is also recovery evidence.
        // DNS/address churn or simply adding another route family is not.
        if (previous != null && previous.defaultRoutes.isEmpty() &&
            path != null && path.defaultRoutes.isNotEmpty() &&
            candidate.priority != null) {
            recoverLosing(candidate)
        }
        if (path != null && !uncertainSource) candidate.linkPath = path
        candidate.dns = values.toList()
        candidate.linksKnown = true
        return true
    }

    @Synchronized fun blocked(key: K, blocked: Boolean): Int? {
        val candidate = candidates[key] ?: return null
        // A first unblocked callback confirms the baseline without altering selection.
        candidate.blockedKnown = true
        if (candidate.blocked == blocked) return null
        val wasSelected = selected.network == key
        candidate.blocked = blocked
        candidate.generation = ++generation
        candidate.probeEpoch = candidate.generation
        refreshSelection()
        return if (wasSelected || selected.network == key)
            networkTypeCode(candidate.priority) * 10 + if (blocked) 1 else 0
        else null
    }

    private fun recoverLosing(candidate: Candidate) {
        if (candidate.losing) {
            candidate.losing = false
            // Old measurements must stay invalid even if the consumer
            // conflates loss/recovery into one final selected snapshot.
            candidate.probeEpoch = ++generation
        }
    }

    @Synchronized fun losing(key: K) {
        // A deadline passing does not mean connectivity recovered. Use the OS lifecycle.
        candidates[key]?.let {
            if (!it.losing) {
                it.losing = true
                it.probeEpoch = ++generation
                refreshSelection()
            }
        }
    }

    @Synchronized fun lost(key: K) {
        if (candidates.remove(key) != null) refreshSelection()
    }

    @Synchronized fun isProbePath(choice: Choice<K>): Boolean {
        val key = choice.network ?: return false
        val candidate = candidates[key] ?: return false
        return selected.network == key && selected.generation == choice.generation &&
            selected.probeEpoch == choice.probeEpoch &&
            candidate.generation == choice.generation && candidate.probeEpoch == choice.probeEpoch &&
            !candidate.losing && !candidate.blocked && candidate.hasRoutableLinks &&
            candidate.priority != null && candidate.priority!! < 20
    }

    @Synchronized fun best(): Choice<K> = selected

    /** Capture the chosen DNS, generation and its diagnostics together. */
    @Synchronized fun observation(): Observation<K> = Observation(selected, diagnosticSnapshot(selected))

    @Synchronized fun pathType(choice: Choice<K>): Int {
        if (selected != choice) return 0
        return networkTypeCode(candidates[choice.network]?.priority)
    }

    @Synchronized fun diagnosticSnapshot(choice: Choice<K>): SelectedPathDiagnostic? {
        if (selected != choice) return null
        val key = choice.network ?: return SelectedPathDiagnostic(false, 0)
        val candidate = candidates[key] ?: return null
        return SelectedPathDiagnostic(
            present = true,
            generation = choice.generation,
            type = networkTypeCode(candidate.priority),
            validation = diagnosticState(candidate.validationKnown, candidate.validated),
            blocked = diagnosticState(candidate.blockedKnown, candidate.blocked),
        )
    }

    private fun refreshSelection() {
        val best = candidates.entries.asSequence()
            .filter { !it.value.blocked && it.value.priority != null && it.value.hasRoutableLinks }
            .minWithOrNull(ordering)
        // Evaluate selection at callback time, not only in the conflated
        // consumer. A Wi-Fi -> cellular -> Wi-Fi sequence can otherwise
        // leave a pre-handoff measurement valid after returning.
        val key = best?.key
        val candidate = best?.value
        if (selected.network != key) candidate?.probeEpoch = ++generation
        val pathGeneration = candidate?.generation ?: 0L
        val dns = candidate?.dns.orEmpty()
        val probeEpoch = candidate?.probeEpoch ?: 0L
        // Unchanged physical snapshots (such as signal changes) neither
        // allocate a new Choice nor invalidate an accepted probe.
        if (selected.network != key || selected.generation != pathGeneration ||
            selected.dns != dns || selected.probeEpoch != probeEpoch) {
            selected = Choice(key, pathGeneration, dns, probeEpoch)
        }
    }
}

/**
 * Android 22–28 can reject an explicitly selected underlying network if that
 * handle disappears between the callback and the VpnService update. The setter
 * is advisory: fall back once to Android's default network, never tear down or
 * restart the VPN on a stale-handle rejection. Modern Android tracks underlying
 * networks itself.
 */
internal fun <K : Any> updateLegacyUnderlyingNetwork(network: K?, setter: (K?) -> Boolean): Boolean {
    fun apply(candidate: K?): Boolean = try {
        setter(candidate)
    } catch (_: RuntimeException) {
        false
    }

    if (apply(network)) return true
    return network != null && apply(null)
}

/** Only transitions of the selected physical path affect existing connections and RTT samples. */
internal class NetworkPublication<K : Any> {
    data class Change(val pathChanged: Boolean, val resetConnections: Boolean, val dnsChanged: Boolean) {
        // Both native operations flush the DNS cache and reset resolver
        // connections. Combine them only for this same owned publication.
        inline fun notifyNative(dns: (resetConnections: Boolean) -> Unit, path: () -> Unit) {
            if (dnsChanged) dns(resetConnections)
            else if (resetConnections) path()
        }
    }

    private var last: NetworkSelection.Choice<K>? = null
    private var hadLivePath = false

    fun accept(next: NetworkSelection.Choice<K>): Change {
        val previous = last
        val changed = previous?.network != next.network ||
            (previous != null && previous.generation != next.generation)
        val reset = changed && hadLivePath
        val dnsChanged = previous?.dns.orEmpty() != next.dns
        last = next
        if (next.network != null) hadLivePath = true
        return Change(changed, reset, dnsChanged)
    }
}


/** The old service may complete teardown after the replacement starts. Never let it
 * clear the replacement's DNS, invalidate its connections, or re-publish stale paths. */
internal class NetworkObserverOwnership {
    private var owner: Any? = null

    @Synchronized fun claim(key: Any, initialize: () -> Unit) {
        owner = key
        initialize()
    }

    @Synchronized fun publish(key: Any, update: () -> Unit): Boolean {
        if (owner !== key) return false
        update()
        return true
    }

    @Synchronized fun release(key: Any, cleanup: () -> Unit) {
        if (owner !== key) return
        owner = null
        cleanup()
    }
}
