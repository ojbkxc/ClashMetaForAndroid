package com.github.kr328.clash.design.model

enum class LocalPurposeSection { Domestic, Overseas }

enum class LocalPurposeKind(val wireName: String, val section: LocalPurposeSection) {
    Google("google", LocalPurposeSection.Overseas),
    AI("ai", LocalPurposeSection.Overseas),
    Streaming("streaming", LocalPurposeSection.Overseas),
    Bilibili("bilibili", LocalPurposeSection.Domestic),
    Douyin("douyin", LocalPurposeSection.Domestic),
    Baidu("baidu", LocalPurposeSection.Domestic),
    TencentVideo("tencent_video", LocalPurposeSection.Domestic),
    TencentSocial("tencent_social", LocalPurposeSection.Domestic),
    Hongguo("hongguo", LocalPurposeSection.Domestic),
    DeepSeek("deepseek", LocalPurposeSection.Domestic),
    Alibaba("alibaba", LocalPurposeSection.Domestic),
    Iqiyi("iqiyi", LocalPurposeSection.Domestic),
    Youku("youku", LocalPurposeSection.Domestic),
    Migu("migu", LocalPurposeSection.Domestic),
    Netease("netease", LocalPurposeSection.Domestic),
    Xiaohongshu("xiaohongshu", LocalPurposeSection.Domestic),
    Microsoft("microsoft", LocalPurposeSection.Overseas),
    Apple("apple", LocalPurposeSection.Overseas),
    GitHub("github", LocalPurposeSection.Overseas),
    GitLab("gitlab", LocalPurposeSection.Overseas),
    HuggingFace("huggingface", LocalPurposeSection.Overseas),
    Perplexity("perplexity", LocalPurposeSection.Overseas),
    Grok("grok", LocalPurposeSection.Overseas),
    Mistral("mistral", LocalPurposeSection.Overseas),
    Poe("poe", LocalPurposeSection.Overseas),
    Cursor("cursor", LocalPurposeSection.Overseas),
    Telegram("telegram", LocalPurposeSection.Overseas),
    WhatsApp("whatsapp", LocalPurposeSection.Overseas),
    Facebook("facebook", LocalPurposeSection.Overseas),
    Instagram("instagram", LocalPurposeSection.Overseas),
    X("x_twitter", LocalPurposeSection.Overseas),
    Reddit("reddit", LocalPurposeSection.Overseas),
    Discord("discord", LocalPurposeSection.Overseas),
    Signal("signal", LocalPurposeSection.Overseas),
    LinkedIn("linkedin", LocalPurposeSection.Overseas),
    TikTok("tiktok", LocalPurposeSection.Overseas),
    Spotify("spotify", LocalPurposeSection.Overseas),
    Twitch("twitch", LocalPurposeSection.Overseas),
    PrimeVideo("prime_video", LocalPurposeSection.Overseas),
    HboMax("hbo_max", LocalPurposeSection.Overseas),
    Hulu("hulu", LocalPurposeSection.Overseas),
    Steam("steam", LocalPurposeSection.Overseas),
    Epic("epic", LocalPurposeSection.Overseas),
    Xbox("xbox", LocalPurposeSection.Overseas),
    PlayStation("playstation", LocalPurposeSection.Overseas),
    Nintendo("nintendo", LocalPurposeSection.Overseas),
    Zoom("zoom", LocalPurposeSection.Overseas),
    Slack("slack", LocalPurposeSection.Overseas),
    Notion("notion", LocalPurposeSection.Overseas),
    Dropbox("dropbox", LocalPurposeSection.Overseas),
    Amazon("amazon", LocalPurposeSection.Overseas),
    Ebay("ebay", LocalPurposeSection.Overseas),
    PayPal("paypal", LocalPurposeSection.Overseas),
    Wikipedia("wikipedia", LocalPurposeSection.Overseas),
    Qwen("qwen", LocalPurposeSection.Domestic),
    Kimi("kimi", LocalPurposeSection.Domestic),
    Doubao("doubao", LocalPurposeSection.Domestic),
    Yuanbao("yuanbao", LocalPurposeSection.Domestic),
    Zhipu("zhipu", LocalPurposeSection.Domestic),
    Kuaishou("kuaishou", LocalPurposeSection.Domestic),
    Weibo("weibo", LocalPurposeSection.Domestic),
    Zhihu("zhihu", LocalPurposeSection.Domestic),
    Douban("douban", LocalPurposeSection.Domestic),
    MangoTV("mango_tv", LocalPurposeSection.Domestic),
    QQMusic("qq_music", LocalPurposeSection.Domestic),
    Kugou("kugou", LocalPurposeSection.Domestic),
    Kuwo("kuwo", LocalPurposeSection.Domestic),
    Jd("jd", LocalPurposeSection.Domestic),
    Pinduoduo("pinduoduo", LocalPurposeSection.Domestic),
    Meituan("meituan", LocalPurposeSection.Domestic),
    Eleme("eleme", LocalPurposeSection.Domestic),
    Alipay("alipay", LocalPurposeSection.Domestic),
    Amap("amap", LocalPurposeSection.Domestic),
    Didi("didi", LocalPurposeSection.Domestic),
    Ctrip("ctrip", LocalPurposeSection.Domestic),
    Fliggy("fliggy", LocalPurposeSection.Domestic),
    Railway("railway_12306", LocalPurposeSection.Domestic),
    Wps("wps", LocalPurposeSection.Domestic),
    Feishu("feishu", LocalPurposeSection.Domestic),
    Dingtalk("dingtalk", LocalPurposeSection.Domestic),
    TencentMeeting("tencent_meeting", LocalPurposeSection.Domestic),
    AliDrive("alicloud_drive", LocalPurposeSection.Domestic),
    Quark("quark", LocalPurposeSection.Domestic),
    Xunlei("xunlei", LocalPurposeSection.Domestic),
    Huawei("huawei", LocalPurposeSection.Domestic),
    Xiaomi("xiaomi", LocalPurposeSection.Domestic);

    fun matches(query: String, localizedLabel: String): Boolean {
        val needle = query.trim()
        return needle.isEmpty() || localizedLabel.contains(needle, ignoreCase = true) ||
            wireName.replace('_', ' ').contains(needle.replace('_', ' '), ignoreCase = true) ||
            when (this) {
                Google -> listOf("Google", "Gmail", "Google Maps", "Google Drive", "Google Play", "谷歌")
                AI -> listOf("ChatGPT", "OpenAI", "Claude", "Anthropic", "Gemini")
                Streaming -> listOf("YouTube", "Netflix", "Disney+", "迪士尼", "网飞", "奈飞")
                else -> emptyList()
            }.any { it.contains(needle, ignoreCase = true) }
    }

    companion object {
        fun fromWire(value: String): LocalPurposeKind? = values().firstOrNull { it.wireName == value }
    }
}

enum class LocalPurposeStatus(val wireName: String) {
    Unavailable("unavailable"), Pending("pending"), Applied("applied"), Inactive("inactive"),
    Invalid("invalid"), FollowSubscription("follow_subscription"), Conflict("conflict"), Failed("failed");

    companion object {
        fun fromWire(value: String): LocalPurposeStatus? = values().firstOrNull { it.wireName == value }
    }
}

/** Server readback only: no saving to preferences, no assumed effective route. */
data class LocalPurposeRoutes(
    val profileId: String,
    val revision: String,
    val generation: String,
    val routes: Map<LocalPurposeKind, String>,
    val selectableGroups: List<String>,
    val status: LocalPurposeStatus,
) {
    private val hasRevision: Boolean
        get() = profileId.isNotBlank() && revision.isNotBlank() && generation.isNotBlank()

    val canEdit: Boolean
        get() = hasRevision && status in setOf(
            LocalPurposeStatus.Applied, LocalPurposeStatus.Invalid, LocalPurposeStatus.FollowSubscription
        )

    // Pending/invalid rules may not have a live selectable group list. Still
    // allow explicit removal via CAS, rather than leaving a stale overlay trapped.
    val canRestore: Boolean
        get() = hasRevision && (canEdit || status == LocalPurposeStatus.Pending)

    fun canChoose(purpose: LocalPurposeKind): Boolean =
        (canEdit && selectableGroups.any { it != group(purpose) }) || (canRestore && group(purpose).isNotEmpty())

    fun group(purpose: LocalPurposeKind): String = routes[purpose].orEmpty()

    fun canChange(purpose: LocalPurposeKind, group: String): Boolean =
        group != this.group(purpose) && (if (group.isEmpty()) canRestore else canEdit && group in selectableGroups)
}
