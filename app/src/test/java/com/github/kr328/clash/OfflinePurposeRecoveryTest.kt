package com.github.kr328.clash

import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeSection
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.design.model.LocalPurposeRecovery
import org.junit.Assert.*
import org.junit.Test

class OfflinePurposeRecoveryTest {
    private fun snapshot(
        status: LocalPurposeStatus = LocalPurposeStatus.Invalid,
        routes: Map<LocalPurposeKind, String> = mapOf(LocalPurposeKind.Google to "old-group"),
        revision: String = "revision-a",
    ) = LocalPurposeRoutes("profile-a", revision, "generation-a", routes, emptyList(), status)

    @Test fun allSupportedPurposeIdsRoundTripAndAreSeparatedWithoutSyntheticRows() {
        val overseas = setOf("google", "ai", "streaming")
        val domestic = setOf("bilibili", "douyin", "baidu", "tencent_video", "tencent_social", "hongguo",
            "deepseek", "alibaba", "iqiyi", "youku", "migu", "netease", "xiaohongshu")
        val all = LocalPurposeKind.values()
        assertEquals(92, all.size)
        assertEquals(92, all.map { it.wireName }.distinct().size)
        val overseasActual = all.filter { it.section == LocalPurposeSection.Overseas }.map { it.wireName }.toSet()
        assertEquals(47, overseasActual.size)
        assertTrue(overseasActual.containsAll(overseas))
        val domesticActual = all.filter { it.section == LocalPurposeSection.Domestic }.map { it.wireName }.toSet()
        assertEquals(45, domesticActual.size)
        assertTrue(domesticActual.containsAll(domestic))
        all.forEach { assertEquals(it, LocalPurposeKind.fromWire(it.wireName)) }
        for (unknown in listOf("wechat", "", "GOOGLE", "tencent", "douyinx"))
            assertNull(LocalPurposeKind.fromWire(unknown))
    }

    @Test fun purposeSearchMatchesLocalizedLabelOrExactWireNameFragments() {
        assertTrue(LocalPurposeKind.Bilibili.matches("哔哩", "哔哩哔哩"))
        assertTrue(LocalPurposeKind.TencentVideo.matches("tencent video", "腾讯视频"))
        assertTrue(LocalPurposeKind.TencentVideo.matches("TENCENT_VIDEO", "腾讯视频"))
        assertFalse(LocalPurposeKind.TencentSocial.matches("tencent video", "腾讯社交"))
        assertFalse(LocalPurposeKind.DeepSeek.matches("流媒体", "DeepSeek"))
        assertTrue(LocalPurposeKind.DeepSeek.matches(" ", "DeepSeek"))
    }

    @Test fun offlineRecoveryClearOnlyForAnExplicitExistingRuleAllKinds() {
        for (purpose in LocalPurposeKind.values()) {
            val pending = snapshot(LocalPurposeStatus.Pending, mapOf(purpose to "old"))
            val invalid = pending.copy(status = LocalPurposeStatus.Invalid)
            for (state in listOf(pending, invalid, invalid.copy(selectableGroups = listOf("new")))) {
                assertTrue(LocalPurposeRecovery.canClear(state, purpose, "", offline = true))
                assertFalse(LocalPurposeRecovery.canClear(state, purpose, "new", offline = true))
                assertFalse(LocalPurposeRecovery.canClear(state, purpose, "", offline = false))
                assertFalse(LocalPurposeRecovery.canClear(state, purpose, "", offline = true) &&
                    state.group(purpose).isEmpty())
            }
        }
        assertFalse(LocalPurposeRecovery.canClear(snapshot(), LocalPurposeKind.AI, "", offline = true))
        assertFalse(LocalPurposeRecovery.canClear(snapshot().copy(revision = ""), LocalPurposeKind.Google, "", offline = true))
    }

    @Test fun oneClearRetainsOtherDraftsAndOnlyReadBackEmptyFollowSubscriptionCanReconnect() {
        val before = snapshot(routes = linkedMapOf(LocalPurposeKind.Google to "old-a",
            LocalPurposeKind.Bilibili to "old-b"))
        val partial = snapshot(routes = mapOf(LocalPurposeKind.Bilibili to "old-b"), revision = "revision-b")
        assertEquals(LocalPurposeRecovery.Outcome.ClearedOne,
            LocalPurposeRecovery.outcome(before, LocalPurposeKind.Google, partial))
        val restored = snapshot(LocalPurposeStatus.FollowSubscription, emptyMap(), "revision-c")
        assertEquals(LocalPurposeRecovery.Outcome.Restored,
            LocalPurposeRecovery.outcome(partial, LocalPurposeKind.Bilibili, restored))
        assertEquals(LocalPurposeRecovery.Outcome.Unconfirmed,
            LocalPurposeRecovery.outcome(before, LocalPurposeKind.Google, restored))
    }

    @Test fun staleProfileSourceConflictAndFailedWriteNeverBecomeSuccessfulRecovery() {
        val before = snapshot()
        val restored = snapshot(LocalPurposeStatus.FollowSubscription, emptyMap(), "revision-b")
        val purpose = LocalPurposeKind.Google
        assertEquals(LocalPurposeRecovery.Outcome.Conflict,
            LocalPurposeRecovery.outcome(before, purpose, restored.copy(status = LocalPurposeStatus.Conflict)))
        assertEquals(LocalPurposeRecovery.Outcome.Conflict,
            LocalPurposeRecovery.outcome(before, purpose, restored.copy(profileId = "different-profile")))
        assertEquals(LocalPurposeRecovery.Outcome.Conflict,
            LocalPurposeRecovery.outcome(before, purpose, restored.copy(generation = "different-generation")))
        for (invalid in listOf(restored.copy(status = LocalPurposeStatus.Failed),
            restored.copy(status = LocalPurposeStatus.Unavailable),
            restored.copy(status = LocalPurposeStatus.Pending), restored.copy(revision = before.revision),
            restored.copy(revision = ""), restored.copy(profileId = ""), restored.copy(generation = ""))) {
            assertEquals(LocalPurposeRecovery.Outcome.Unconfirmed, LocalPurposeRecovery.outcome(before, purpose, invalid))
        }
    }

    @Test fun conflictResponseDoesNotAuthorizeAnotherClearUntilExplicitRefresh() {
        val state = snapshot(LocalPurposeStatus.Conflict, mapOf(LocalPurposeKind.Google to "new-group"))
        assertFalse(LocalPurposeRecovery.canClear(state, LocalPurposeKind.Google, "", offline = true))
        val refreshed = state.copy(status = LocalPurposeStatus.Invalid, revision = "revision-c")
        assertTrue(LocalPurposeRecovery.canClear(refreshed, LocalPurposeKind.Google, "", offline = true))
    }
    @Test fun inheritingAParentIsNotAnExplicitRecoveryRowAndConflictingReceiptIsUnconfirmed() {
        val before = snapshot(routes = mapOf(LocalPurposeKind.AI to "old", LocalPurposeKind.Claude to "other"))
        assertFalse(LocalPurposeRecovery.canClear(before, LocalPurposeKind.OpenAI, "", offline = true))
        val childCleared = before.copy(routes = before.routes - LocalPurposeKind.Claude, revision = "revision-b")
        assertEquals("old", childCleared.effectiveLocalGroup(LocalPurposeKind.Claude))
        assertEquals(LocalPurposeRecovery.Outcome.ClearedOne, LocalPurposeRecovery.outcome(before, LocalPurposeKind.Claude, childCleared))
        assertEquals(LocalPurposeRecovery.Outcome.Unconfirmed, LocalPurposeRecovery.outcome(before, LocalPurposeKind.Claude,
            childCleared.copy(status = LocalPurposeStatus.FollowSubscription)))
    }
    @Test fun disabledRustReceiptNeverAllowsOrConfirmsOfflineRecovery() {
        val old = snapshot(LocalPurposeStatus.Invalid, mapOf(LocalPurposeKind.Google to "old"))
        val disabled = old.copy(status = LocalPurposeStatus.Unsupported)
        assertFalse(LocalPurposeRecovery.canClear(disabled, LocalPurposeKind.Google, "", offline = true))
        val apparent = disabled.copy(routes = emptyMap(), revision = "next")
        assertEquals(LocalPurposeRecovery.Outcome.Unconfirmed,
            LocalPurposeRecovery.outcome(old, LocalPurposeKind.Google, apparent))
    }
}
