package com.github.kr328.clash.design.model

import java.net.URI
import java.util.Locale

object CustomWebsiteRoute {
    const val MAX_ROUTES = 32
    private const val PREFIX = "website:"
    private val reserved = setOf("local", "localhost", "internal", "lan", "home", "test", "invalid")
    private val label = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")

    fun normalizeId(raw: String): String? {
        if (raw.any(Char::isISOControl)) return null
        val trimmed = raw.trim()
        if (trimmed.length !in 1..253 || trimmed.any {
                it !in 'a'..'z' && it !in 'A'..'Z' && it !in '0'..'9' && it != '.' && it != '-'
            }) return null
        val host = trimmed.lowercase(Locale.ROOT)
        val labels = host.split('.')
        if (labels.size < 2 || labels.any { !label.matches(it) }) return null
        val last = labels.last()
        if (last in reserved || last.none { it in 'a'..'z' }) return null
        return PREFIX + host
    }

    /** Accept a pasted ordinary web URL for editing only. Keep only its exact
     * host; no path, port, credentials, query, fragment, or network lookup is
     * carried into the saved route ID. Storage/native validation stays strict. */
    fun normalizePastedId(raw: String): String? {
        if (raw.length > 8192 || raw.any(Char::isISOControl)) return null
        normalizeId(raw)?.let { return it }
        val trimmed = raw.trim()
        if (trimmed.startsWith("//") || trimmed.contains('\\') || trimmed.isEmpty()) return null
        val candidate = if (trimmed.startsWith("http://", ignoreCase = true) ||
            trimmed.startsWith("https://", ignoreCase = true)) trimmed else "https://$trimmed"
        val url = try { URI(candidate) } catch (_: java.net.URISyntaxException) { return null }
        if (!url.scheme.equals("https", ignoreCase = true) && !url.scheme.equals("http", ignoreCase = true)) return null
        if (url.rawUserInfo != null || url.port !in -1..65535 || url.port == 0) return null
        val host = url.host ?: return null
        // A URI with an empty explicit port or other non-host authority is
        // ambiguous and must not silently be normalized.
        if (!url.rawAuthority.equals(host + if (url.port == -1) "" else ":" + url.port, ignoreCase = true)) return null
        return normalizeId(host)
    }

    fun host(id: String): String? = if (id.startsWith(PREFIX))
        id.substring(PREFIX.length).takeIf { normalizeId(it) == id } else null
}

enum class LocalPurposeSection { Domestic, HongKong, Overseas }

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
    Xiaomi("xiaomi", LocalPurposeSection.Domestic),
    OpenAI("openai", LocalPurposeSection.Overseas),
    Claude("claude", LocalPurposeSection.Overseas),
    Gemini("gemini", LocalPurposeSection.Overseas),
    YouTube("youtube", LocalPurposeSection.Overseas),
    Netflix("netflix", LocalPurposeSection.Overseas),
    DisneyPlus("disneyplus", LocalPurposeSection.Overseas);

    val defaultPurpose: LocalPurposeKind?
        get() = when (this) {
            OpenAI, Claude, Gemini -> AI
            YouTube, Netflix, DisneyPlus -> Streaming
            else -> null
        }

    fun matches(query: String, localizedLabel: String): Boolean {
        val needle = query.trim()
        return needle.isEmpty() || localizedLabel.contains(needle, ignoreCase = true) ||
            wireName.replace('_', ' ').contains(needle.replace('_', ' '), ignoreCase = true) ||
            when (this) {
                Google -> listOf("Google", "Gmail", "Google Maps", "Google Drive", "Google Play", "谷歌")
                AI -> listOf("AI default", "AI 默认")
                OpenAI -> listOf("ChatGPT", "Chat GPT", "OpenAI", "Open AI")
                Claude -> listOf("Anthropic", "Claude")
                Gemini -> listOf("Gemini", "Google Gemini", "AI Studio")
                Streaming -> listOf("Media default", "流媒体默认")
                YouTube -> listOf("YouTube", "You Tube", "油管")
                Netflix -> listOf("Netflix", "网飞", "奈飞")
                DisneyPlus -> listOf("Disney+", "Disney Plus", "迪士尼")
                Bilibili -> listOf("B站", "哔哩哔哩", "嗶哩嗶哩", "Bili")
                Douyin -> listOf("抖音", "Dou Yin")
                Baidu -> listOf("百度")
                TencentVideo -> listOf("腾讯视频", "騰訊視頻", "Tencent Video")
                TencentSocial -> listOf("微信", "WeChat", "QQ", "Qzone", "朋友圈")
                DeepSeek -> listOf("Deep Seek", "深度求索")
                Alibaba -> listOf("淘宝", "淘寶", "天猫", "天貓", "1688", "Taobao", "Tmall")
                Xiaohongshu -> listOf("小红书", "小紅書", "RedNote", "XHS")
                Microsoft -> listOf("微软", "微軟", "Office", "Outlook")
                Apple -> listOf("苹果", "蘋果", "iCloud")
                GitHub -> listOf("Git Hub")
                GitLab -> listOf("Git Lab")
                HuggingFace -> listOf("Hugging Face")
                Telegram -> listOf("电报", "電報", "TG")
                WhatsApp -> listOf("Whats App")
                Facebook -> listOf("脸书", "臉書")
                Instagram -> listOf("IG")
                X -> listOf("Twitter", "推特")
                LinkedIn -> listOf("Linked In", "领英", "領英")
                TikTok -> listOf("Tik Tok")
                PrimeVideo -> listOf("Prime Video")
                HboMax -> listOf("HBO Max")
                PlayStation -> listOf("Play Station", "PSN")
                Nintendo -> listOf("任天堂", "Switch")
                Qwen -> listOf("通义千问", "通義千問", "千问")
                Kimi -> listOf("月之暗面", "Moonshot")
                Zhipu -> listOf("智谱", "智譜", "ChatGLM")
                Jd -> listOf("京东", "京東")
                Meituan -> listOf("美团", "美團", "大众点评", "大眾點評")
                Amap -> listOf("高德")
                Didi -> listOf("滴滴")
                Railway -> listOf("12306")
                Wps -> listOf("金山文档", "金山文檔")
                AliDrive -> listOf("阿里云盘", "阿里雲盤")
                else -> emptyList()
            }.any { it.contains(needle, ignoreCase = true) }
    }

    companion object {
        private val byWire = values().associateBy { it.wireName }
        fun fromWire(value: String): LocalPurposeKind? = byWire[value]
    }
}

enum class LocalPurposeStatus(val wireName: String) {
    Unavailable("unavailable"), Unsupported("unsupported"), Pending("pending"), Applied("applied"), Inactive("inactive"),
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
    val customRoutes: Map<String, String> = emptyMap(),
    val failure: Int? = null,
) {
    internal val hasRevision: Boolean
        get() = profileId.isNotBlank() && revision.isNotBlank() && generation.isNotBlank() &&
            customRoutes.size <= CustomWebsiteRoute.MAX_ROUTES &&
            customRoutes.all { (id, target) -> CustomWebsiteRoute.host(id) != null && target.isNotBlank() }

    val canEdit: Boolean
        get() = hasRevision && status in setOf(
            LocalPurposeStatus.Applied, LocalPurposeStatus.Invalid, LocalPurposeStatus.FollowSubscription
        )

    // Pending/invalid rules may not have a live selectable group list. Still
    // allow explicit removal via CAS, rather than leaving a stale overlay trapped.
    val canRestore: Boolean
        get() = hasRevision && (canEdit || status == LocalPurposeStatus.Pending)

    val canResetAll: Boolean
        get() = canRestore && (routes.values.any { it.isNotEmpty() } || customRoutes.isNotEmpty())

    fun canChoose(purpose: LocalPurposeKind): Boolean =
        canChoose(purpose.wireName)

    fun canChoose(purposeId: String): Boolean =
        canChange(purposeId, "") || selectableGroups.any { canChange(purposeId, it) }

    fun group(purpose: LocalPurposeKind): String = routes[purpose].orEmpty()

    fun group(purposeId: String): String = LocalPurposeKind.fromWire(purposeId)?.let(::group)
        ?: if (CustomWebsiteRoute.host(purposeId) != null) customRoutes[purposeId].orEmpty() else ""

    /** Only a locally saved category is inherited; never infer a target from a node name. */
    fun inheritedGroup(purpose: LocalPurposeKind): String =
        purpose.defaultPurpose?.let(::group).orEmpty()

    fun effectiveLocalGroup(purpose: LocalPurposeKind): String =
        group(purpose).ifEmpty { inheritedGroup(purpose) }

    fun canChange(purpose: LocalPurposeKind, group: String): Boolean = canChange(purpose.wireName, group)

    /** A refreshed object with the same CAS identity is safe to use; object identity is not. */
    fun sameRevision(other: LocalPurposeRoutes): Boolean =
        hasRevision && other.hasRevision && profileId == other.profileId &&
            revision == other.revision && generation == other.generation

    /** Verify the acknowledged edit without assuming that a saved rule is loaded. */
    fun acknowledges(before: LocalPurposeRoutes, purposeId: String, target: String): Boolean {
        if (before.status == LocalPurposeStatus.Unsupported || !hasRevision ||
            profileId != before.profileId || generation != before.generation ||
            revision == before.revision || status in setOf(LocalPurposeStatus.Conflict,
                LocalPurposeStatus.Failed, LocalPurposeStatus.Unavailable, LocalPurposeStatus.Unsupported)) return false
        if (purposeId == RESET_ALL) return target.isEmpty() && routes.isEmpty() && customRoutes.isEmpty()
        val oldRoutes = before.routes.filterValues { it.isNotEmpty() }
        val newRoutes = routes.filterValues { it.isNotEmpty() }
        val kind = LocalPurposeKind.fromWire(purposeId)
        return if (kind != null) {
            val expected = (oldRoutes - kind) + if (target.isEmpty()) emptyMap() else mapOf(kind to target)
            newRoutes == expected && customRoutes == before.customRoutes
        } else if (CustomWebsiteRoute.host(purposeId) != null) {
            val expected = (before.customRoutes - purposeId) +
                if (target.isEmpty()) emptyMap() else mapOf(purposeId to target)
            newRoutes == oldRoutes && customRoutes == expected
        } else false
    }

    companion object {
        const val RESET_ALL = "__reset_all__"
    }

    fun canChange(purposeId: String, group: String): Boolean {
        if (purposeId == RESET_ALL) return group.isEmpty() && canResetAll
        val kind = LocalPurposeKind.fromWire(purposeId)
        if (kind == null && CustomWebsiteRoute.host(purposeId) == null) return false
        val current = this.group(purposeId)
        if (group.isEmpty()) return canRestore && current.isNotEmpty()
        if (!canEdit || group !in selectableGroups || group.isBlank()) return false
        if (kind == null && purposeId !in customRoutes && customRoutes.size >= CustomWebsiteRoute.MAX_ROUTES) return false
        return group != current || status == LocalPurposeStatus.Invalid
    }
}
