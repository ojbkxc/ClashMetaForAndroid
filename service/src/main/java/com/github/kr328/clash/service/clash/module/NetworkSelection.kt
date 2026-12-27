package com.github.kr328.clash.service.clash.module

/** Selection is driven by callback lifetimes, never wall time. No sensitive link details are logged. */
internal class NetworkSelection<K : Any> {
    data class Choice<K>(val network: K?, val generation: Long, val dns: List<String>, val probeEpoch: Long = generation)
    /** Only interface/default-router changes invalidate a path; DHCP DNS updates and
     * address-list churn (such as temporary IPv6 addresses) do not close live traffic. */
    data class LinkPath(val interfaceName: String?, val defaultRoutes: Set<String>, val nat64Prefix: String? = null)

    private data class Candidate(
        var generation: Long,
        var priority: Int?,
        var validated: Boolean,
        var losing: Boolean = false,
        var dns: List<String> = emptyList(),
        var linksKnown: Boolean = true,
        var linkPath: LinkPath? = null,
        var blocked: Boolean = false,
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
    private var preferred: K? = null

    @Synchronized fun available(key: K, priority: Int?, validated: Boolean, dns: List<String>, linksKnown: Boolean = true, path: LinkPath? = null) {
        val existing = candidates[key]
        if (existing == null) {
            candidates[key] = Candidate(++generation, priority, validated, dns = dns.toList(), linksKnown = linksKnown, linkPath = path)
        } else {
            // Duplicate availability from a callback is not a different physical path.
            if (existing.losing) existing.probeEpoch = ++generation
            existing.losing = false
            if (priority != null) {
                updateCapabilities(existing, priority, validated)
                if (linksKnown) {
                    updateLinks(existing, dns, path)
                }
            }
        }
        best()
    }

    @Synchronized fun capabilities(key: K, priority: Int?, validated: Boolean) {
        candidates[key]?.let { updateCapabilities(it, priority, validated) }
        best()
    }

    private fun updateCapabilities(candidate: Candidate, priority: Int?, validated: Boolean) {
        // If the same Android handle was temporarily disallowed and restored before
        // the consumer wakes, the former measurements/connection path are stale.
        if (candidate.priority != null && candidate.priority != priority) {
            candidate.generation = ++generation
            candidate.probeEpoch = candidate.generation
        }
        candidate.priority = priority
        candidate.validated = validated
    }

    @Synchronized fun dns(key: K, values: List<String>, path: LinkPath? = null) {
        candidates[key]?.let { updateLinks(it, values, path) }
        best()
    }

    private fun updateLinks(candidate: Candidate, values: List<String>, path: LinkPath?) {
        val previous = candidate.linkPath
        // Adding a second address-family default route does not break traffic already
        // using an existing path. Replacement/removal or interface changes do.
        if (path != null && previous != null &&
            ((previous.interfaceName != null && previous.interfaceName != path.interfaceName) ||
                !path.defaultRoutes.containsAll(previous.defaultRoutes) ||
                (previous.nat64Prefix != null && previous.nat64Prefix != path.nat64Prefix))) {
            candidate.generation = ++generation
            candidate.probeEpoch = candidate.generation
        } else if (candidate.linksKnown && (candidate.dns != values ||
                (previous != null && path != null && previous.nat64Prefix != path.nat64Prefix))) {
            // DNS/NAT64 additions need fresh hostname test results but should not
            // terminate existing connections on an unchanged physical path.
            candidate.probeEpoch = ++generation
        }
        if (path != null) candidate.linkPath = path
        candidate.dns = values.toList()
        candidate.linksKnown = true
    }

    @Synchronized fun blocked(key: K, blocked: Boolean) {
        candidates[key]?.let {
            if (it.blocked != blocked) {
                it.blocked = blocked
                it.generation = ++generation
                it.probeEpoch = it.generation
            }
        }
        best()
    }

    @Synchronized fun losing(key: K) {
        // A deadline passing does not mean connectivity recovered. Use the OS lifecycle.
        candidates[key]?.let {
            if (!it.losing) {
                it.losing = true
                it.probeEpoch = ++generation
            }
        }
        best()
    }

    @Synchronized fun lost(key: K) {
        candidates.remove(key)
        best()
    }

    @Synchronized fun isProbePath(choice: Choice<K>): Boolean {
        val key = choice.network ?: return false
        val candidate = candidates[key] ?: return false
        return candidate.generation == choice.generation && candidate.probeEpoch == choice.probeEpoch &&
            !candidate.losing && !candidate.blocked && candidate.hasRoutableLinks &&
            candidate.priority != null && candidate.priority!! < 20 &&
            best().let { it.network == key && it.generation == choice.generation && it.probeEpoch == choice.probeEpoch }
    }

    @Synchronized fun best(): Choice<K> {
        val best = candidates.entries.asSequence().filter { !it.value.blocked && it.value.priority != null && it.value.hasRoutableLinks }.minWithOrNull(
            compareBy<Map.Entry<K, Candidate>>(
                { it.value.losing }, { !it.value.validated }, { it.value.priority!! },
                { it.key != preferred }, { it.value.generation }
            )
        )
        // Evaluate selection at callback time, not only in the conflated
        // consumer. A Wi-Fi -> cellular -> Wi-Fi sequence can otherwise
        // leave a pre-handoff measurement valid after returning.
        if (preferred != best?.key) {
            best?.value?.probeEpoch = ++generation
            preferred = best?.key
        }
        return Choice(best?.key, best?.value?.generation ?: 0L, best?.value?.dns.orEmpty(),
            best?.value?.probeEpoch ?: 0L)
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
    data class Change(val pathChanged: Boolean, val resetConnections: Boolean, val dnsChanged: Boolean)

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
