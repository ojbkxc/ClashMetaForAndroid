package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class HistoryPrivacyTest {
    @Test fun goAggregatedRootNeverMislabelsCompetingServices() {
        assertNull(HistorySiteLabels.label("google.com", true))
        assertNull(HistorySiteLabels.label("qq.com", true))
        assertNull(HistorySiteLabels.label("gemini.google.com", true))
        assertEquals("service:openai", HistorySiteLabels.label("openai.com", true))
        assertEquals("service:openai", HistorySiteLabels.label("chatgpt.com", true))
        assertNull(HistorySiteLabels.label("example.com", true))
        assertEquals("service:gemini", HistorySiteLabels.label("gemini.google.com", false))
        assertEquals("service:google", HistorySiteLabels.label("accounts.google.com", false))
        assertEquals("example.co.uk", HistorySiteLabels.label("private.example.co.uk", false))
        for (s in listOf("https://foo.example.com/path", "user@foo.example.com", "127.0.0.1", "2001:db8::1", "localhost"))
            assertNull(HistorySiteLabels.label(s, false))
    }

    @Test fun stableLeafSnapshotIsReusedWithoutMutableOrRetiredAliases() {
        for (engine in listOf(ConnectionEngine.GO, ConnectionEngine.RUST)) {
            val cache = HistoryLeafCatalogue()
            val scope = ConnectionScope(engine, UUID(0, 1), UUID(0, 2), 1L)
            val groups = (0 until 4096).map { "Node $it" to false }
            cache.remember(scope, scope, groups)
            val initial = cache.names(scope)
            assertEquals(4096, initial.size)
            repeat(30) { assertSame(initial, cache.names(scope)) }
            try {
                (initial as MutableSet<String>).remove("Node 0")
                fail("published snapshot must reject mutation")
            } catch (_: UnsupportedOperationException) {
                assertTrue("Node 0" in cache.names(scope))
            }
            // Full snapshot does not admit arbitrary extra name.
            cache.rememberSelected(scope, scope, "New Node")
            assertSame(initial, cache.names(scope))
            cache.remember(scope, scope, listOf("Only Leaf" to false, "Group" to true))
            val replacement = cache.names(scope)
            assertEquals(setOf("Only Leaf"), replacement)
            assertEquals(4096, initial.size)
            cache.rememberSelected(scope, scope, "New Node")
            assertEquals(setOf("Only Leaf", "New Node"), cache.names(scope))
            assertEquals(setOf("Only Leaf"), replacement)
            assertTrue(cache.names(scope.copy(generation = 2)).isEmpty())
            assertTrue(cache.names(scope).isEmpty())
        }
    }

    @Test fun leafCacheUsesOnlyExactReadyScopeAndExistingNames() {
        val cache = HistoryLeafCatalogue()
        val scope = ConnectionScope(ConnectionEngine.GO, UUID(0, 1), UUID(0, 2), 1L)
        cache.remember(scope, scope, listOf("Japan 1" to false, "Group" to true))
        assertEquals(setOf("Japan 1"), cache.names(scope))
        cache.rememberSelected(scope, scope, "Hong Kong 1")
        assertEquals(setOf("Japan 1", "Hong Kong 1"), cache.names(scope))
        assertTrue(cache.names(scope.copy(generation = 2)).isEmpty())
        cache.remember(scope, scope, listOf("x" to false, "x" to true))
        assertTrue(cache.names(scope).isEmpty())
        cache.remember(scope, scope.copy(engine = ConnectionEngine.RUST), listOf("x" to false))
        assertTrue(cache.names(scope).isEmpty())
    }
}
