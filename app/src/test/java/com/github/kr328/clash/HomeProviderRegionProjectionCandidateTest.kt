package com.github.kr328.clash

import com.github.kr328.clash.common.region.RouteRegionCatalog
import com.github.kr328.clash.common.region.RouteSubscriptionHint
import org.junit.Assert.*
import org.junit.Test

// Test-only scope: a future source must use actual profile lock and ready/group receipt.
private data class ProviderScope(val profile: String, val generation: Long, val mode: String, val groupToken: String)
private class ProviderProjectionCandidate {
    private data class Entry(val scope: ProviderScope, val revision: Long, val ids: List<String>)
    private var current: Entry? = null
    var builds = 0; private set
    fun clear() { current = null }
    fun accept(expected: ProviderScope, observed: ProviderScope, revision: Long, available: Boolean, names: List<String>?): List<String>? {
        if (!available || expected != observed || revision <= 0) { clear(); return null }
        val old = current
        if (old != null && old.scope == observed && old.revision == revision) {
            if (names != null) { clear(); return null }
            return old.ids
        }
        if (names == null || names.size > RouteRegionCatalog.MAX_STATIC_LEAVES) { clear(); return null }
        val catalog = RouteRegionCatalog.build(names.filterNot(RouteSubscriptionHint::matches)) ?: run { clear(); return null }
        builds++
        val ids = catalog.regionIds.toList()
        if (ids.size > 249 || ids.distinct().size != ids.size || ids.any { it.length != 2 || it.any { c -> c !in 'A'..'Z' } }) { clear(); return null }
        current = Entry(observed, revision, ids)
        return ids
    }
}
class HomeProviderRegionProjectionCandidateTest {
    private val scope = ProviderScope("profile-fixture", 1L, "Rule", "opaque-group")
    @Test fun onceOnlySharedClassificationAndNoRawNamesOnWire() {
        val projection = ProviderProjectionCandidate()
        val names = listOf("日本东京1-private-fixture", "新加坡2", "美国香港混合线路", "剩余流量：10 GiB")
        val ids = projection.accept(scope, scope, 1L, true, names)!!
        assertEquals(setOf("JP", "SG"), ids.toSet())
        repeat(30) { assertEquals(ids, projection.accept(scope, scope, 1L, true, null)) }
        assertEquals(1, projection.builds)
        val wire = ids.joinToString(prefix = "[", postfix = "]") { "\"$it\"" }
        assertFalse(wire.contains("private-fixture")); assertTrue(wire.toByteArray().size < 1500)
        assertNull(projection.accept(scope, scope, 1L, true, listOf("美国")))
        assertNull(projection.accept(scope, scope, 1L, true, null))
        assertEquals(ids, projection.accept(scope, scope, 2L, true, names))
        assertNull(projection.accept(scope.copy(generation = 2L), scope, 2L, true, null))
        assertNull(projection.accept(scope, scope, 2L, true, null))
        assertNull(projection.accept(scope, scope, 3L, false, names))
        assertNull(projection.accept(scope, scope, 4L, true, List(4097) { "Japan $it" }))
    }
}
