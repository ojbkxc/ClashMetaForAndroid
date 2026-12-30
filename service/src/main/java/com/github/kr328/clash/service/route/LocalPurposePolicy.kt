package com.github.kr328.clash.service.route

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.util.UUID
import java.security.MessageDigest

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

    /** Existing conservative Rust admission: no saved website overlays are
     * silently omitted while the runtime policy capability remains disabled. */
    fun requireUnwiredRustCompatible() {
        check(routes.isEmpty()) { "subscription:rust:website-routes" }
    }

    /** Each explicit edit authorizes only the selected purpose, never stale siblings. */
    fun edit(purpose: String, group: String, source: String, generation: String, fingerprint: String = ""): LocalPurposePolicy {
        require(acceptsPurpose(purpose))
        require(group.length <= 256 && group.toByteArray(Charsets.UTF_8).size <= 512 && group.none { it.isISOControl() || it == ',' })
        require(group.isEmpty() || digest.matches(fingerprint))
        val binding = if (group.isEmpty()) null else LocalPurposeBinding(purpose, group, source, generation, fingerprint)
        if (routes.firstOrNull { it.purpose == purpose } == binding) return this
        val retained = routes.filterNot { it.purpose == purpose }
        val next = if (binding == null) retained else retained + binding
        require(capacityAllowed(next))
        if (next == routes) return this
        return copy(revision = UUID.randomUUID().toString(), routes = next)
    }

    /** Explicit reset of only this profile's local overlay. Never touches the subscription. */
    fun reset(): LocalPurposePolicy =
        if (routes.isEmpty()) this else copy(revision = UUID.randomUUID().toString(), routes = emptyList())

    fun validate(id: UUID): LocalPurposePolicy {
        require(profileId == id.toString())
        require(revision == "0" || runCatching { UUID.fromString(revision).toString() == revision }.getOrDefault(false))
        require(revision != "0" || routes.isEmpty())
        require(capacityAllowed(routes) && routes.map { it.purpose }.distinct().size == routes.size)
        require(routes.all { acceptsPurpose(it.purpose) && it.group.isNotEmpty() && it.group.length <= 256 && it.group.toByteArray(Charsets.UTF_8).size <= 512 &&
            it.group.none { c -> c.isISOControl() || c == ',' } &&
            digest.matches(it.source) && digest.matches(it.generation) &&
            (it.fingerprint.isEmpty() || digest.matches(it.fingerprint)) })
        return this
    }

    companion object {
        val purposes = setOf("google", "ai", "openai", "claude", "gemini", "streaming", "youtube", "netflix", "disneyplus", "bilibili", "douyin", "baidu",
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
        const val MAX_CUSTOM_WEBSITES = 32
        private const val WEBSITE_PREFIX = "website:"
        private val forbiddenWebsiteSuffixes = setOf("local", "localhost", "internal", "lan", "home", "test", "invalid")

        /** Canonical exact DNS host only. Never parse a URL or infer a domain from it. */
        fun websiteHost(purpose: String): String? {
            if (!purpose.startsWith(WEBSITE_PREFIX) || purpose.length > WEBSITE_PREFIX.length + 253) return null
            val host = purpose.substring(WEBSITE_PREFIX.length)
            val labels = host.split('.')
            if (labels.size < 2 || labels.any { label ->
                    label.length !in 1..63 || label.first() == '-' || label.last() == '-' ||
                        label.any { c -> c !in 'a'..'z' && c !in '0'..'9' && c != '-' }
                }) return null
            val suffix = labels.last()
            if (suffix in forbiddenWebsiteSuffixes || suffix.none { it in 'a'..'z' }) return null
            return host
        }

        fun acceptsPurpose(purpose: String): Boolean = purpose in purposes || websiteHost(purpose) != null

        private fun capacityAllowed(routes: List<LocalPurposeBinding>): Boolean =
            routes.size <= purposes.size + MAX_CUSTOM_WEBSITES &&
                routes.count { it.purpose.startsWith(WEBSITE_PREFIX) } <= MAX_CUSTOM_WEBSITES

        // Bind the receipt/CAS token to both source identity and raw config.
        // Historical saved binding.generation digests remain readable.
        fun bindGeneration(source: String, configGeneration: String): String {
            require(digest.matches(source) && digest.matches(configGeneration))
            return MessageDigest.getInstance("SHA-256")
                .digest("purpose-generation-v2:$source:$configGeneration".toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it.toInt() and 255) }
        }

        const val MAX_POLICY_BYTES = 192 * 1024
        private val digest = Regex("[0-9a-f]{64}")
    }
}


/** Explicit generated serializer: stable in a shrunk release and used by the
 * actual AtomicFile path as well as host tests. Limits are enforced both ways. */
internal object LocalPurposePolicyCodec {
    private val json = Json { encodeDefaults = true; ignoreUnknownKeys = false }

    fun encode(id: UUID, policy: LocalPurposePolicy): ByteArray =
        json.encodeToString(LocalPurposePolicy.serializer(), policy.validate(id))
            .toByteArray(Charsets.UTF_8).also {
                require(it.size <= LocalPurposePolicy.MAX_POLICY_BYTES)
            }

    fun decode(id: UUID, bytes: ByteArray): LocalPurposePolicy {
        require(bytes.size <= LocalPurposePolicy.MAX_POLICY_BYTES)
        // Malformed UTF-8 must not silently change a saved route identifier.
        val text = Charsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(bytes)).toString()
        LocalPolicyJsonKeys.requireUnique(text)
        return json.decodeFromString(LocalPurposePolicy.serializer(), text).validate(id)
    }
}
