package com.github.kr328.clash.design.model

import com.github.kr328.clash.design.model.LocalPurposeKind.*

/** Presentation only: IDs and native routing precedence are unchanged. */
enum class LocalPurposeFilter {
    Common, Configured, All, Banks, Websites, AI, Media, Social, Gaming, Work, Shopping, Daily;

    val isWebsiteCategory: Boolean get() = this == Banks || this == Websites

    val isScope: Boolean get() = this == Common || this == Configured || this == All

    // A category operates on the full catalog. Global text search has no active chip.
    fun selectedChips(query: String): Set<LocalPurposeFilter> = when {
        query.isNotBlank() -> emptySet()
        isScope -> setOf(this)
        else -> setOf(All, this)
    }

    private fun category(purpose: LocalPurposeKind): LocalPurposeFilter =
        when (purpose) {
            LocalPurposeKind.AI, OpenAI, Claude, Gemini, DeepSeek, HuggingFace, Perplexity, Grok, Mistral, Poe, Cursor,
            Qwen, Kimi, Doubao, Yuanbao, Zhipu -> LocalPurposeFilter.AI
            Streaming, YouTube, Netflix, DisneyPlus, Bilibili, Douyin, TencentVideo, Hongguo, Iqiyi, Youku, Migu,
            Netease, TikTok, Spotify, Twitch, PrimeVideo, HboMax, Hulu, Kuaishou,
            MangoTV, QQMusic, Kugou, Kuwo -> LocalPurposeFilter.Media
            TencentSocial, Xiaohongshu, Telegram, WhatsApp, Facebook, Instagram, X,
            Reddit, Discord, Signal, LinkedIn, Weibo, Zhihu, Douban -> LocalPurposeFilter.Social
            Steam, Epic, Xbox, PlayStation, Nintendo -> LocalPurposeFilter.Gaming
            Microsoft, GitHub, GitLab, Zoom, Slack, Notion, Dropbox, Wps, Feishu,
            Dingtalk, TencentMeeting, AliDrive -> LocalPurposeFilter.Work
            Alibaba, Amazon, Ebay, PayPal, Jd, Pinduoduo, Meituan, Eleme, Alipay -> LocalPurposeFilter.Shopping
            Google, Baidu, Apple, Wikipedia, Amap, Didi, Ctrip, Fliggy, Railway,
            Quark, Xunlei, Huawei, Xiaomi -> LocalPurposeFilter.Daily
        }

    fun includes(purpose: LocalPurposeKind, configured: Boolean): Boolean = when (this) {
        Common -> purpose in common
        Configured -> configured
        Banks, Websites -> false
        All -> true
        else -> category(purpose) == this
    }

    companion object {
        // Fixed starter selection, not observed usage, ranking or automatic route.
        private val common = setOf(Google, LocalPurposeKind.AI, OpenAI, Claude, Gemini, Streaming, YouTube, Netflix, DisneyPlus, DeepSeek, TencentSocial,
            Bilibili, Douyin, Telegram, TikTok, Xiaohongshu, GitHub, Steam)
    }
}

/** Read-only projection of the native receipt, never a claim that specific traffic matched. */
enum class LocalPurposeRouteState { Follow, Loaded, Pending, Inactive, Reselect, Unverified }

object LocalPurposeBrowse {
    /** Search spans the entire catalog except offline recovery, which only shows saved rows. */
    fun visible(snapshot: LocalPurposeRoutes, filter: LocalPurposeFilter, query: String,
                restoreOnly: Boolean, label: (LocalPurposeKind) -> String): List<LocalPurposeKind> {
        if (!snapshot.hasRevision) return emptyList()
        val needle = query.trim()
        if (!restoreOnly && needle.isEmpty() && filter.isWebsiteCategory) return emptyList()
        val host = if ('.' !in needle) null else CustomWebsiteRoute.normalizePastedId(needle)?.let(CustomWebsiteRoute::host)
        return LocalPurposeKind.values().filter {
            val configured = snapshot.group(it).isNotEmpty()
            when {
                restoreOnly && !configured -> false
                needle.isNotEmpty() -> it.matches(needle, label(it)) ||
                    LocalPurposeDomains.matches(it, needle, host) ||
                    snapshot.effectiveLocalGroup(it).contains(needle, ignoreCase = true)
                restoreOnly -> true
                else -> filter.includes(it, configured)
            }
        }.sortedWith(compareBy<LocalPurposeKind> { it.section.ordinal }
            .thenBy { snapshot.group(it).isEmpty() }
            .thenBy { (it.defaultPurpose ?: it).ordinal }.thenBy { it.ordinal })
    }

    fun visibleCustom(snapshot: LocalPurposeRoutes, filter: LocalPurposeFilter, query: String,
                      restoreOnly: Boolean): List<String> {
        if (!snapshot.hasRevision) return emptyList()
        val needle = query.trim()
        val normalizedHost = if ('.' !in needle) null else CustomWebsiteRoute.normalizePastedId(needle)?.let(CustomWebsiteRoute::host)
        if (!restoreOnly && needle.isEmpty() && filter !in setOf(LocalPurposeFilter.All, LocalPurposeFilter.Configured, LocalPurposeFilter.Websites)) return emptyList()
        return snapshot.customRoutes.keys.filter { id ->
            // A saved preset already has a named row in its region.
            if (LocalPurposeWebsites.find(id) != null) return@filter false
            val host = CustomWebsiteRoute.host(id) ?: return@filter false
            needle.isEmpty() || host == normalizedHost || host.contains(needle, ignoreCase = true) ||
                snapshot.group(id).contains(needle, ignoreCase = true)
        }.sorted()
    }

    fun state(snapshot: LocalPurposeRoutes, purpose: LocalPurposeKind): LocalPurposeRouteState =
        state(snapshot, purpose.wireName)

    fun state(snapshot: LocalPurposeRoutes, purposeId: String): LocalPurposeRouteState =
        state(snapshot, purposeId, snapshot.hasRevision) { it in snapshot.selectableGroups }

    internal fun state(snapshot: LocalPurposeRoutes, purposeId: String, validReceipt: Boolean,
                       offered: (String) -> Boolean): LocalPurposeRouteState {
        if (!validReceipt || snapshot.status == LocalPurposeStatus.Unsupported)
            return LocalPurposeRouteState.Unverified
        val kind = LocalPurposeKind.fromWire(purposeId)
        if (kind == null && CustomWebsiteRoute.host(purposeId) == null) return LocalPurposeRouteState.Unverified
        val group = kind?.let(snapshot::effectiveLocalGroup) ?: snapshot.group(purposeId)
        if (group.isEmpty()) return LocalPurposeRouteState.Follow
        return when (snapshot.status) {
            LocalPurposeStatus.Applied -> if (offered(group))
                LocalPurposeRouteState.Loaded else LocalPurposeRouteState.Reselect
            LocalPurposeStatus.Pending -> LocalPurposeRouteState.Pending
            LocalPurposeStatus.Inactive -> LocalPurposeRouteState.Inactive
            LocalPurposeStatus.Invalid -> LocalPurposeRouteState.Reselect
            else -> LocalPurposeRouteState.Unverified
        }
    }
}
