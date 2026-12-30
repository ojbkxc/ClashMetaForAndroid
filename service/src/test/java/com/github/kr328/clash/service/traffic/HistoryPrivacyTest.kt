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
