package com.github.kr328.clash

import com.github.kr328.clash.design.model.*
import com.github.kr328.clash.util.partitionPurposeEntries
import org.junit.Assert.*
import org.junit.Test

class CustomWebsiteReadbackTest {
    private fun state(custom: Map<String, String> = emptyMap()) = LocalPurposeRoutes(
        "id", "rev", "gen", mapOf(LocalPurposeKind.AI to "A"), listOf("A", "B"),
        LocalPurposeStatus.Applied, custom
    )

    @Test fun partitionRejectsIllegalDuplicateExcessiveAndEmptyEntries() {
        val (builtIn, custom) = partitionPurposeEntries(listOf("ai" to "A", "website:example.com" to "B"))
        assertEquals(mapOf(LocalPurposeKind.AI to "A"), builtIn)
        assertEquals(mapOf("website:example.com" to "B"), custom)
        val malformed = listOf(
            listOf("ai" to "A", "ai" to "B"),
            listOf("website:example.com" to "A", "website:example.com" to "B"),
            listOf("website:Example.com" to "A"), listOf("unknown" to "A"),
            listOf("ai" to ""), listOf("ai" to "x,y"),
            (1..33).map { "website:x$it.example.com" to "A" }
        )
        malformed.forEach { assertTrue(runCatching { partitionPurposeEntries(it) }.isFailure) }
    }

    @Test fun offlineRecoveryRequiresBothCompleteMapsAndNeverRestoresEarly() {
        val id = "website:example.com"
        val before = state(mapOf(id to "B"))
        val partial = before.copy(routes = emptyMap(), revision = "next", status = LocalPurposeStatus.Invalid)
        assertEquals(LocalPurposeRecovery.Outcome.ClearedOne, LocalPurposeRecovery.outcome(before, LocalPurposeKind.AI, partial))
        assertEquals(LocalPurposeRecovery.Outcome.Unconfirmed,
            LocalPurposeRecovery.outcome(before, LocalPurposeKind.AI, partial.copy(customRoutes = emptyMap())))
        assertTrue(LocalPurposeRecovery.canClear(partial, id, "", offline = true))
        assertFalse(LocalPurposeRecovery.canClear(partial, id, "A", offline = true))
        assertFalse(LocalPurposeRecovery.canClear(partial, id, "", offline = false))
        assertEquals(LocalPurposeRecovery.Outcome.Restored, LocalPurposeRecovery.outcome(partial, id,
            partial.copy(customRoutes = emptyMap(), revision = "final", status = LocalPurposeStatus.FollowSubscription)))
        assertEquals(LocalPurposeRecovery.Outcome.Unconfirmed, LocalPurposeRecovery.outcome(before, id,
            before.copy(routes = emptyMap(), customRoutes = emptyMap(), revision = "next", status = LocalPurposeStatus.FollowSubscription)))
    }
}
