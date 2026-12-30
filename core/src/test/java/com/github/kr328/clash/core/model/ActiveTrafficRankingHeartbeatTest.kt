package com.github.kr328.clash.core.model

import kotlinx.serialization.json.Json
import org.junit.Assert.*
import org.junit.Test

class ActiveTrafficRankingHeartbeatTest {
    @Test fun legacyDisplayDefaultsFalseAndExactTypedRenewalRoundTrips() {
        val old = """{"profileId":"fixture","generation":1,"complete":true,"applications":[],"websites":[],"nodes":[]}"""
        val decoded = Json.decodeFromString(ActiveTrafficRanking.serializer(), old)
        assertFalse(decoded.historyViewRenewed)
        val renewed = decoded.copy(historyViewRenewed = true)
        val encoded = Json.encodeToString(ActiveTrafficRanking.serializer(), renewed)
        assertTrue(Json.decodeFromString(ActiveTrafficRanking.serializer(), encoded).historyViewRenewed)
        assertEquals(decoded.applications, renewed.applications)
        assertEquals(decoded.complete, renewed.complete)
        assertFalse(renewed.copy(historyViewRenewed = false).historyViewRenewed)
    }
}
