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

    @Test fun unsupportedReceiptRetainsRowsButNeverAuthorizesEditOrRestore() {
        assertEquals(LocalPurposeStatus.Unsupported, LocalPurposeStatus.fromWire("unsupported"))
        val state = snapshot(LocalPurposeStatus.Unsupported, "old-group", listOf("actual-group"))
            .copy(customRoutes = mapOf("website:example.com" to "actual-group"))
        assertEquals("old-group", state.group(LocalPurposeKind.Google))
        assertEquals("actual-group", state.group("website:example.com"))
        assertFalse(state.canEdit)
        assertFalse(state.canRestore)
        assertFalse(state.canResetAll)
        assertFalse(state.canChoose(LocalPurposeKind.Google))
        assertFalse(state.canChange(LocalPurposeKind.Google, "actual-group"))
        assertFalse(state.canChange(LocalPurposeKind.Google, ""))
        assertFalse(state.canChange("website:example.com", ""))
        assertFalse(state.canChange(LocalPurposeRoutes.RESET_ALL, ""))
        assertFalse(state.copy(routes = emptyMap(), customRoutes = emptyMap()).canEdit)
        val apparentEdit = state.copy(revision = "next", routes = emptyMap())
        assertFalse(apparentEdit.acknowledges(state, "google", ""))
        assertFalse(apparentEdit.copy(status = LocalPurposeStatus.Applied).acknowledges(state, "google", ""))
    }

    @Test fun unsupportedExplanationExistsInEveryWebsiteRouteLocale() {
        val repo = generateSequence(java.io.File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
        val locales = repo.resolve("design/src/main/res").listFiles().orEmpty().filter {
            it.isDirectory && it.name.startsWith("values") && it.resolve("local_purpose_routes.xml").isFile
        }
        assertTrue(locales.map { it.name }.containsAll(listOf("values","values-zh","values-zh-rHK","values-zh-rTW")))
        for (locale in locales) {
            val doc = javax.xml.parsers.DocumentBuilderFactory.newInstance().newDocumentBuilder()
                .parse(locale.resolve("local_purpose_routes.xml"))
            val strings = doc.getElementsByTagName("string")
            val matches = (0 until strings.length).map { strings.item(it) as org.w3c.dom.Element }
                .filter { it.getAttribute("name") == "local_purpose_status_unsupported" }
            assertEquals(locale.name, 1, matches.size)
            assertTrue(locale.name, matches.single().textContent.isNotBlank())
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
            "deepseek", "alibaba", "iqiyi", "youku", "migu", "netease", "xiaohongshu",
            "qwen", "kimi", "doubao", "yuanbao", "zhipu",
            "kuaishou", "weibo", "zhihu", "douban", "mango_tv",
            "qq_music", "kugou", "kuwo", "jd", "pinduoduo",
            "meituan", "eleme", "alipay", "amap", "didi",
            "ctrip", "fliggy", "railway_12306", "wps", "feishu",
            "dingtalk", "tencent_meeting", "alicloud_drive", "quark", "xunlei",
            "huawei", "xiaomi")
        val overseas = setOf("google", "ai", "openai", "claude", "gemini", "streaming", "youtube", "netflix", "disneyplus",
            "microsoft", "apple", "github", "gitlab", "huggingface",
            "perplexity", "grok", "mistral", "poe", "cursor",
            "telegram", "whatsapp", "facebook", "instagram", "x_twitter",
            "reddit", "discord", "signal", "linkedin", "tiktok",
            "spotify", "twitch", "prime_video", "hbo_max", "hulu",
            "steam", "epic", "xbox", "playstation", "nintendo",
            "zoom", "slack", "notion", "dropbox", "amazon",
            "ebay", "paypal", "wikipedia")
        val actual = LocalPurposeKind.values()
        assertEquals(domestic, actual.filter { it.section == LocalPurposeSection.Domestic }.map { it.wireName }.toSet())
        assertEquals(overseas, actual.filter { it.section == LocalPurposeSection.Overseas }.map { it.wireName }.toSet())
        assertEquals(92, actual.size)
        assertTrue((domestic + overseas).all { LocalPurposeKind.fromWire(it)?.wireName == it })
        assertNull(LocalPurposeKind.fromWire("unknown-provider"))
        assertNull(LocalPurposeKind.fromWire("DeepSeek"))
    }

    @Test fun serviceSearchMatchesLocalizedLabelOrStableIdAndEachServiceInheritsIndependently() {
        assertTrue(LocalPurposeKind.OpenAI.matches("ChatGPT", "ChatGPT / OpenAI"))
        assertTrue(LocalPurposeKind.DisneyPlus.matches("Disney Plus", "Disney+"))
        assertFalse(LocalPurposeKind.AI.matches("ChatGPT", "AI 默认"))
        assertTrue(LocalPurposeKind.YouTube.matches("YouTube", "YouTube"))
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
    @Test fun invalidSavedGroupCanBeExplicitlyReconfirmedOnlyIfStillOffered() {
        val invalid = snapshot(LocalPurposeStatus.Invalid, "actual-group")
        assertTrue(invalid.canChange(LocalPurposeKind.Google, "actual-group"))
        assertFalse(invalid.copy(selectableGroups = emptyList()).canChange(LocalPurposeKind.Google, "actual-group"))
        assertFalse(invalid.copy(status = LocalPurposeStatus.Applied).canChange(LocalPurposeKind.Google, "actual-group"))
        assertFalse(invalid.copy(status = LocalPurposeStatus.Pending).canChange(LocalPurposeKind.Google, "actual-group"))
    }

    @Test fun savedReceiptMustMatchExactEditAndKeepAllOtherRules() {
        val before = snapshot(LocalPurposeStatus.FollowSubscription).copy(
            routes = emptyMap(), customRoutes = emptyMap())
        val saved = before.copy(revision = "8", status = LocalPurposeStatus.Pending,
            routes = mapOf(LocalPurposeKind.OpenAI to "actual-group"))
        assertTrue(saved.acknowledges(before, "openai", "actual-group"))
        assertFalse(saved.copy(profileId = "different").acknowledges(before, "openai", "actual-group"))
        assertFalse(saved.copy(generation = "changed").acknowledges(before, "openai", "actual-group"))
        assertFalse(saved.copy(status = LocalPurposeStatus.Conflict).acknowledges(before, "openai", "actual-group"))
        assertFalse(saved.copy(revision = before.revision).acknowledges(before, "openai", "actual-group"))
        assertFalse(saved.copy(customRoutes = mapOf("website:example.com" to "actual-group"))
            .acknowledges(before, "openai", "actual-group"))
        assertTrue(before.sameRevision(before.copy(selectableGroups = emptyList())))
        assertFalse(before.sameRevision(saved))
    }

    @Test fun individualRestoreAndAllDefaultsAreDistinctAndScoped() {
        val before = snapshot(LocalPurposeStatus.Applied).copy(
            routes = mapOf(LocalPurposeKind.AI to "parent", LocalPurposeKind.OpenAI to "child"),
            customRoutes = mapOf("website:example.com" to "actual-group"))
        assertTrue(before.canResetAll)
        assertTrue(before.canChange(LocalPurposeRoutes.RESET_ALL, ""))
        assertFalse(before.canChange(LocalPurposeRoutes.RESET_ALL, "actual-group"))
        val restored = before.copy(revision = "8", status = LocalPurposeStatus.Pending,
            routes = mapOf(LocalPurposeKind.AI to "parent"))
        assertTrue(restored.acknowledges(before, "openai", ""))
        assertEquals("parent", restored.effectiveLocalGroup(LocalPurposeKind.OpenAI))
        assertFalse(restored.acknowledges(before, LocalPurposeRoutes.RESET_ALL, ""))
        val reset = restored.copy(revision = "9", status = LocalPurposeStatus.FollowSubscription,
            routes = emptyMap(), customRoutes = emptyMap())
        assertTrue(reset.acknowledges(restored, LocalPurposeRoutes.RESET_ALL, ""))
        assertFalse(reset.canResetAll)
        assertFalse(before.copy(status = LocalPurposeStatus.Conflict).canResetAll)
    }

    @Test fun websiteReceiptAddEditRemoveMustRetainBuiltInRules() {
        val before = snapshot(LocalPurposeStatus.Applied, "kept")
        val id = "website:example.com"
        val add = before.copy(revision = "8", status = LocalPurposeStatus.Pending,
            customRoutes = mapOf(id to "first"))
        assertTrue(add.acknowledges(before, id, "first"))
        assertFalse(add.copy(routes = emptyMap()).acknowledges(before, id, "first"))
        val edit = add.copy(revision = "9", customRoutes = mapOf(id to "second"))
        assertTrue(edit.acknowledges(add, id, "second"))
        val clear = edit.copy(revision = "10", customRoutes = emptyMap())
        assertTrue(clear.acknowledges(edit, id, ""))
        assertFalse(edit.copy(status = LocalPurposeStatus.Invalid).acknowledges(edit, id, "second"))
    }
}
