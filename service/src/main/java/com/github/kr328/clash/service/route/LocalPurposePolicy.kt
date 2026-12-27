package com.github.kr328.clash.service.route

import kotlinx.serialization.Serializable
import java.util.UUID

@Serializable
internal data class LocalPurposeBinding(
    val purpose: String,
    val group: String,
    val source: String,
    val generation: String,
    val fingerprint: String = "", // Historical unverified records remain readable but cannot activate.
)

@Serializable
internal data class LocalPurposePolicy(
    val profileId: String,
    val revision: String = "0",
    val routes: List<LocalPurposeBinding> = emptyList(),
) {
    fun validFor(source: String): Boolean =
        routes.all { it.source == source && digest.matches(it.fingerprint) }

    /** Each explicit edit authorizes only the selected purpose, never stale siblings. */
    fun edit(purpose: String, group: String, source: String, generation: String, fingerprint: String = ""): LocalPurposePolicy {
        require(purpose in purposes)
        require(group.length <= 256 && group.toByteArray(Charsets.UTF_8).size <= 512 && group.none { it.isISOControl() || it == ',' })
        require(group.isEmpty() || digest.matches(fingerprint))
        val retained = routes.filterNot { it.purpose == purpose }
        val next = if (group.isEmpty()) retained else retained + LocalPurposeBinding(purpose, group, source, generation, fingerprint)
        if (next == routes) return this
        return copy(revision = UUID.randomUUID().toString(), routes = next)
    }

    fun validate(id: UUID): LocalPurposePolicy {
        require(profileId == id.toString())
        require(revision == "0" || runCatching { UUID.fromString(revision).toString() == revision }.getOrDefault(false))
        require(revision != "0" || routes.isEmpty())
        require(routes.size <= purposes.size && routes.map { it.purpose }.distinct().size == routes.size)
        require(routes.all { it.purpose in purposes && it.group.isNotEmpty() && it.group.length <= 256 && it.group.toByteArray(Charsets.UTF_8).size <= 512 &&
            it.group.none { c -> c.isISOControl() || c == ',' } &&
            digest.matches(it.source) && digest.matches(it.generation) &&
            (it.fingerprint.isEmpty() || digest.matches(it.fingerprint)) })
        return this
    }

    companion object {
        val purposes = setOf("google", "ai", "streaming", "bilibili", "douyin", "baidu",
            "tencent_video", "tencent_social", "hongguo", "deepseek", "alibaba", "iqiyi",
            "youku", "migu", "netease", "xiaohongshu",
            "microsoft", "apple", "github", "gitlab", "huggingface",
            "perplexity", "grok", "mistral", "poe", "cursor",
            "telegram", "whatsapp", "facebook", "instagram", "x_twitter",
            "reddit", "discord", "signal", "linkedin", "tiktok",
            "spotify", "twitch", "prime_video", "hbo_max", "hulu",
            "steam", "epic", "xbox", "playstation", "nintendo",
            "zoom", "slack", "notion", "dropbox", "amazon",
            "ebay", "paypal", "wikipedia", "qwen", "kimi",
            "doubao", "yuanbao", "zhipu", "kuaishou", "weibo",
            "zhihu", "douban", "mango_tv", "qq_music", "kugou",
            "kuwo", "jd", "pinduoduo", "meituan", "eleme",
            "alipay", "amap", "didi", "ctrip", "fliggy",
            "railway_12306", "wps", "feishu", "dingtalk", "tencent_meeting",
            "alicloud_drive", "quark", "xunlei", "huawei", "xiaomi")
        const val MAX_POLICY_BYTES = 192 * 1024
        private val digest = Regex("[0-9a-f]{64}")
    }
}
