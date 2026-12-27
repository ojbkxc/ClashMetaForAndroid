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
    Xiaohongshu("xiaohongshu", LocalPurposeSection.Domestic);

    fun matches(query: String, localizedLabel: String): Boolean {
        val needle = query.trim()
        return needle.isEmpty() || localizedLabel.contains(needle, ignoreCase = true) ||
            wireName.replace('_', ' ').contains(needle.replace('_', ' '), ignoreCase = true)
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
