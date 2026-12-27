package com.github.kr328.clash.service.clash.module

/** Selection is driven by callback lifetimes, never wall time. No sensitive link details are logged. */
internal class NetworkSelection<K : Any> {
    data class Choice<K>(val network: K?, val generation: Long, val dns: List<String>)
    private data class Candidate(
        val generation: Long,
        var priority: Int?,
        var validated: Boolean,
        var losing: Boolean = false,
        var dns: List<String> = emptyList()
    )

    private val candidates = LinkedHashMap<K, Candidate>()
    private var generation = 0L
    private var preferred: K? = null

    @Synchronized fun available(key: K, priority: Int?, validated: Boolean, dns: List<String>) {
        val existing = candidates[key]
        if (existing == null) {
            candidates[key] = Candidate(++generation, priority, validated, dns = dns.toList())
        } else {
            // Duplicate availability from a callback is not a different physical path.
            existing.losing = false
            if (priority != null) {
                existing.priority = priority
                existing.validated = validated
                existing.dns = dns.toList()
            }
        }
    }

    @Synchronized fun capabilities(key: K, priority: Int?, validated: Boolean) {
        candidates[key]?.apply {
            this.priority = priority
            this.validated = validated
        }
    }

    @Synchronized fun dns(key: K, values: List<String>) {
        candidates[key]?.dns = values.toList()
    }

    @Synchronized fun losing(key: K) {
        // A deadline passing does not mean connectivity recovered. Use the OS lifecycle.
        candidates[key]?.losing = true
    }

    @Synchronized fun lost(key: K) {
        candidates.remove(key)
    }

    @Synchronized fun isProbePath(choice: Choice<K>): Boolean {
        val key = choice.network ?: return false
        val candidate = candidates[key] ?: return false
        return candidate.generation == choice.generation && !candidate.losing &&
            candidate.priority != null && candidate.priority!! < 20 &&
            best().let { it.network == key && it.generation == choice.generation }
    }

    @Synchronized fun best(): Choice<K> {
        val best = candidates.entries.filter { it.value.priority != null }.minWithOrNull(
            compareBy<Map.Entry<K, Candidate>>(
                { it.value.losing }, { !it.value.validated }, { it.value.priority!! },
                { it.key != preferred }, { it.value.generation }
            )
        )
        preferred = best?.key
        return Choice(best?.key, best?.value?.generation ?: 0L, best?.value?.dns.orEmpty())
    }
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
