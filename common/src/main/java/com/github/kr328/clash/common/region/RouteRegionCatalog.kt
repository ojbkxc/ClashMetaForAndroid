package com.github.kr328.clash.common.region

import java.util.Collections

/** A single immutable, name-based catalogue for an already verified active
 * subscription's eligible static leaf list. This class authorizes nothing;
 * host must bind source digest, profile, runtime revision and target identities.
 * Unknown/conflicting/insufficiently explicit labels remain in allNames and
 * historical browse matches, never in automatic regional members.
 */
class RouteRegionCatalog private constructor(
    allNames: List<String>,
    byName: Map<String, String>,
    byRegion: Map<String, List<String>>,
    // Exact legacy matches, cached once per distinct loaded name; may overlap.
    browseByName: Map<String, List<String>>,
) {
    val allNames: List<String> = Collections.unmodifiableList(ArrayList(allNames))
    private val byName: Map<String, String> = Collections.unmodifiableMap(LinkedHashMap(byName))
    private val byRegion: Map<String, List<String>> = Collections.unmodifiableMap(byRegion.mapValues {
        Collections.unmodifiableList(ArrayList(it.value))
    })
    private val browseByName: Map<String, List<String>> = Collections.unmodifiableMap(browseByName.mapValues {
        Collections.unmodifiableList(ArrayList(it.value))
    })
    /** Existing preset order, then dynamic flags; no fabricated regions. */
    val regionIds: List<String> = Collections.unmodifiableList(RouteRegionPreset.regionIdsInOrder().filter { it in this.byRegion })

    fun regionId(name: String): String? = byName[name]
    fun members(id: String): List<String> = byRegion[id].orEmpty()
    fun matches(name: String, regionId: String?): Boolean = regionId == null || byName[name] == regionId

    /** Strict unique-membership counts (automatic eligibility ceiling only).
     * Never replace the outer legacy browsing counts with this map: labels
     * matching several countries remain visible in each matching browse pill. */
    fun countsByPattern(scopeNames: Collection<String> = allNames): Map<String, Int> {
        val scope = scopeNames.toHashSet()
        val counts = HashMap<String, Int>()
        var total = 0
        for (name in allNames) if (name in scope) {
            total++
            byName[name]?.let { counts[it] = (counts[it] ?: 0) + 1 }
        }
        return linkedMapOf("" to total).also { out ->
            for (id in regionIds) {
                val n = counts[id] ?: continue
                RouteRegionPreset.patternForRegionId(id)?.let { out[it] = n }
            }
        }
    }

    /** Preserve the exact outer ProxyDesign count semantics, including
     * multi-labelled nodes and region order. Browsing grants no route approval. */
    fun browseCountsByPattern(scopeNames: Collection<String> = allNames): Map<String, Int> {
        val scope = scopeNames.toHashSet()
        val counts = HashMap<String, Int>()
        var total = 0
        for (name in allNames) if (name in scope) {
            total++
            browseByName.getValue(name).forEach { id -> counts[id] = (counts[id] ?: 0) + 1 }
        }
        return linkedMapOf("" to total).also { out ->
            for (id in RouteRegionPreset.regionIdsInOrder()) {
                val n = counts[id] ?: continue
                RouteRegionPreset.patternForRegionId(id)?.let { out[it] = n }
            }
        }
    }

    /** Fixed-leaf browsing uses the same historical matchers as ProxyDesign,
     * while [members] remains strict and disjoint for automatic targets.
     * Unknown custom patterns remain an outer browsing concern, not a route ID. */
    fun browseMatches(name: String, pattern: String): Boolean {
        val ids = browseByName[name] ?: return false
        val canonical = RouteRegionPreset.canonical(pattern)
        // Canonical browsing chips use only the same exact legacy keys.
        // A flag alias of an established preset is not itself that broad
        // filter, so do not silently broaden it.
        return canonical.isEmpty() || browseRegionByPattern[canonical]?.let { it in ids } == true
    }

    companion object {
        const val MAX_STATIC_LEAVES = 4096
        const val MAX_NAME_CHARS = 512

        private fun validLabel(name: String) = name.isNotBlank() && name.length <= MAX_NAME_CHARS &&
            name.none { Character.isISOControl(it) }

        /** The globe needs only distinct IDs, never sorted leaves or browsing indexes. */
        fun homeRegionIds(names: Collection<String>): List<String>? {
            if (names.size > MAX_STATIC_LEAVES) return null
            val ids = HashSet<String>()
            for (name in names) {
                if (!validLabel(name)) return null
                if (RouteSubscriptionHint.matches(name)) continue
                RouteRegionPreset.classifyAutomatic(name)?.let(ids::add)
            }
            return RouteRegionPreset.regionIdsInOrder().filter { it in ids }
        }

        private val browseRegionByPattern by lazy {
            RouteRegionPreset.regionIdsInOrder().mapNotNull { id ->
                RouteRegionPreset.patternForRegionId(id)?.let { pattern -> pattern to id }
            }.toMap()
        }

        /** Caller supplies trusted eligible static leaves (duplicates
         * may reflect display repetition, not ambiguous underlying adapters).
         * On malformed/oversize inventory, caller must report unavailable,
         * not silently truncate or reuse an obsolete catalogue. */
        fun build(eligibleLeafNames: Collection<String>): RouteRegionCatalog? {
            if (eligibleLeafNames.size > MAX_STATIC_LEAVES || !eligibleLeafNames.all(::validLabel)) return null
            val names = eligibleLeafNames.distinct().sorted()
            val byName = linkedMapOf<String, String>()
            val buckets = linkedMapOf<String, MutableList<String>>()
            val browse = linkedMapOf<String, List<String>>()
            for (name in names) {
                val ids = RouteRegionPreset.matchingRegionIds(name)
                browse[name] = ids
                val id = RouteRegionPreset.automaticRegionId(name, ids) ?: continue
                byName[name] = id
                buckets.getOrPut(id) { mutableListOf() }.add(name)
            }
            return RouteRegionCatalog(names, byName.toMap(), buckets.mapValues { it.value.toList() }, browse.toMap())
        }
    }
}
