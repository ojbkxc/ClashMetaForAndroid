package com.github.kr328.clash

import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeSection
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import org.junit.Assert.*
import org.junit.Test

class LocalPurposeRoutesTest {
    private fun snapshot(status: LocalPurposeStatus, configured: String = "", selectable: List<String> = listOf("actual-group")) =
        LocalPurposeRoutes("profile-id", "7", "source-revision",
            mapOf(LocalPurposeKind.Google to configured), selectable, status)

    @Test fun defaultFollowsSubscriptionAndOnlyActualServerCandidatesCanBeAssigned() {
        val state = snapshot(LocalPurposeStatus.FollowSubscription)
        assertEquals("", state.group(LocalPurposeKind.Google))
        assertEquals("", state.group(LocalPurposeKind.Streaming))
        assertTrue(state.canChange(LocalPurposeKind.Google, "actual-group"))
        assertFalse(state.canChange(LocalPurposeKind.Google, "Google"))
        assertFalse(state.canChange(LocalPurposeKind.Google, ""))
    }

    @Test fun pendingOrInvalidMayRestoreAnExistingRuleButNotGuessANewGroup() {
        val pending = snapshot(LocalPurposeStatus.Pending, "old-group", emptyList())
        val invalid = snapshot(LocalPurposeStatus.Invalid, "old-group", emptyList())
        for (state in listOf(pending, invalid)) {
            assertTrue(state.canChange(LocalPurposeKind.Google, ""))
            assertFalse(state.canChange(LocalPurposeKind.Google, "new-group"))
            assertFalse(state.canChoose(LocalPurposeKind.AI))
        }
    }

    @Test fun conflictInactiveOrMissingRevisionCannotWrite() {
        for (status in listOf(LocalPurposeStatus.Conflict, LocalPurposeStatus.Failed,
            LocalPurposeStatus.Inactive, LocalPurposeStatus.Unavailable)) {
            val state = snapshot(status, "old-group")
            assertFalse(state.canChange(LocalPurposeKind.Google, ""))
            assertFalse(state.canChange(LocalPurposeKind.Google, "actual-group"))
        }
        val missing = snapshot(LocalPurposeStatus.Applied, "old-group").copy(generation = "")
        assertFalse(missing.canChange(LocalPurposeKind.Google, ""))
        assertFalse(missing.canChange(LocalPurposeKind.Google, "actual-group"))
    }

    @Test fun expandedServiceCatalogMatchesExactStableBackendIds() {
        val domestic = setOf("bilibili", "douyin", "baidu", "tencent_video", "tencent_social", "hongguo",
            "deepseek", "alibaba", "iqiyi", "youku", "migu", "netease", "xiaohongshu")
        val overseas = setOf("google", "ai", "streaming")
        val actual = LocalPurposeKind.values()
        assertEquals(domestic, actual.filter { it.section == LocalPurposeSection.Domestic }.map { it.wireName }.toSet())
        assertEquals(overseas, actual.filter { it.section == LocalPurposeSection.Overseas }.map { it.wireName }.toSet())
        assertEquals(16, actual.size)
        assertTrue((domestic + overseas).all { LocalPurposeKind.fromWire(it)?.wireName == it })
        assertNull(LocalPurposeKind.fromWire("unknown-provider"))
        assertNull(LocalPurposeKind.fromWire("DeepSeek"))
    }

    @Test fun serviceSearchMatchesLocalizedLabelOrStableIdAndEachServiceInheritsIndependently() {
        assertTrue(LocalPurposeKind.Bilibili.matches("B站", "B站 / Bilibili"))
        assertTrue(LocalPurposeKind.Bilibili.matches("bili", "哔哩哔哩"))
        assertTrue(LocalPurposeKind.TencentVideo.matches("tencent video", "腾讯视频"))
        assertFalse(LocalPurposeKind.TencentSocial.matches("video", "微信 / QQ"))
        val state = snapshot(LocalPurposeStatus.Applied).copy(
            routes = mapOf(LocalPurposeKind.DeepSeek to "real-AI-group", LocalPurposeKind.TencentSocial to "real-group")
        )
        assertEquals("", state.group(LocalPurposeKind.AI))
        assertEquals("", state.group(LocalPurposeKind.TencentVideo))
        assertEquals("real-AI-group", state.group(LocalPurposeKind.DeepSeek))
        assertTrue(state.canChange(LocalPurposeKind.DeepSeek, ""))
        assertFalse(state.canChange(LocalPurposeKind.AI, ""))
    }
}
