package com.github.kr328.clash.service.model

/** Shared finite native-purpose domain metadata; no rule generation or DNS.
 * Exact and suffix rules keep their original label semantics. */
object PurposeDomainCatalog {
    private val catalog = mapOf(
        "google" to listOf("www.google.com", "google.com", "accounts.google.com", "mail.google.com", "maps.google.com", "www.google.co.jp", "www.google.com.hk", "play.google.com", "drive.google.com"),
        "openai" to listOf("*.openai.com", "*.chatgpt.com", "*.oaistatic.com", "*.oaiusercontent.com"),
        "claude" to listOf("*.anthropic.com", "*.claude.ai"),
        "gemini" to listOf("gemini.google.com", "aistudio.google.com", "generativelanguage.googleapis.com"),
        "youtube" to listOf("*.youtube.com", "*.youtu.be", "*.youtube-nocookie.com", "*.googlevideo.com", "*.ytimg.com"),
        "netflix" to listOf("*.netflix.com", "*.nflxvideo.net", "*.nflximg.net", "*.nflxext.com", "*.nflxso.net"),
        "disneyplus" to listOf("*.disneyplus.com"),
        "bilibili" to listOf("*.bilibili.com"),
        "douyin" to listOf("*.douyin.com"),
        "baidu" to listOf("*.baidu.com"),
        "tencent_video" to listOf("*.v.qq.com", "*.video.qq.com"),
        "tencent_social" to listOf("*.weixin.qq.com", "*.wx.qq.com", "*.im.qq.com", "*.qzone.qq.com"),
        "hongguo" to listOf("*.hongguoduanju.com"),
        "deepseek" to listOf("*.deepseek.com"),
        "alibaba" to listOf("*.taobao.com", "*.tmall.com", "*.1688.com", "*.alibaba.com"),
        "iqiyi" to listOf("*.iqiyi.com", "*.pps.tv", "*.ppstream.com"),
        "youku" to listOf("*.youku.com"),
        "migu" to listOf("*.miguvideo.com"),
        "netease" to listOf("*.music.163.com"),
        "xiaohongshu" to listOf("*.xiaohongshu.com"),
        "microsoft" to listOf("*.microsoft.com", "*.office.com", "*.office365.com", "*.outlook.com"),
        "apple" to listOf("*.apple.com", "*.icloud.com"),
        "github" to listOf("*.github.com", "*.githubusercontent.com"),
        "gitlab" to listOf("*.gitlab.com"),
        "huggingface" to listOf("*.huggingface.co"),
        "perplexity" to listOf("*.perplexity.ai"),
        "grok" to listOf("*.grok.com", "*.x.ai"),
        "mistral" to listOf("*.mistral.ai"),
        "poe" to listOf("*.poe.com"),
        "cursor" to listOf("*.cursor.com"),
        "telegram" to listOf("*.telegram.org", "*.t.me"),
        "whatsapp" to listOf("*.whatsapp.com", "*.whatsapp.net"),
        "facebook" to listOf("*.facebook.com", "*.fbcdn.net"),
        "instagram" to listOf("*.instagram.com", "*.cdninstagram.com"),
        "x_twitter" to listOf("*.x.com", "*.twitter.com", "*.twimg.com"),
        "reddit" to listOf("*.reddit.com", "*.redd.it"),
        "discord" to listOf("*.discord.com", "*.discord.gg"),
        "signal" to listOf("*.signal.org"),
        "linkedin" to listOf("*.linkedin.com"),
        "tiktok" to listOf("*.tiktok.com"),
        "spotify" to listOf("*.spotify.com", "*.scdn.co"),
        "twitch" to listOf("*.twitch.tv", "*.ttvnw.net"),
        "prime_video" to listOf("*.primevideo.com"),
        "hbo_max" to listOf("*.max.com", "*.hbomax.com"),
        "hulu" to listOf("*.hulu.com"),
        "steam" to listOf("*.steampowered.com", "*.steamcommunity.com", "*.steamstatic.com"),
        "epic" to listOf("*.epicgames.com"),
        "xbox" to listOf("*.xbox.com"),
        "playstation" to listOf("*.playstation.com", "*.playstation.net"),
        "nintendo" to listOf("*.nintendo.com", "*.nintendo.net"),
        "zoom" to listOf("*.zoom.us", "*.zoom.com"),
        "slack" to listOf("*.slack.com"),
        "notion" to listOf("*.notion.so", "*.notion.com"),
        "dropbox" to listOf("*.dropbox.com", "*.dropboxusercontent.com"),
        "amazon" to listOf("*.amazon.com"),
        "ebay" to listOf("*.ebay.com"),
        "paypal" to listOf("*.paypal.com"),
        "wikipedia" to listOf("*.wikipedia.org", "*.wikimedia.org"),
        "qwen" to listOf("*.qwen.ai"),
        "kimi" to listOf("*.kimi.com", "*.moonshot.cn"),
        "doubao" to listOf("*.doubao.com"),
        "yuanbao" to listOf("*.yuanbao.tencent.com"),
        "zhipu" to listOf("*.bigmodel.cn", "*.chatglm.cn"),
        "kuaishou" to listOf("*.kuaishou.com"),
        "weibo" to listOf("*.weibo.com", "*.weibo.cn"),
        "zhihu" to listOf("*.zhihu.com"),
        "douban" to listOf("*.douban.com"),
        "mango_tv" to listOf("*.mgtv.com"),
        "qq_music" to listOf("*.y.qq.com"),
        "kugou" to listOf("*.kugou.com"),
        "kuwo" to listOf("*.kuwo.cn"),
        "jd" to listOf("*.jd.com"),
        "pinduoduo" to listOf("*.pinduoduo.com", "*.yangkeduo.com"),
        "meituan" to listOf("*.meituan.com", "*.dianping.com"),
        "eleme" to listOf("*.ele.me"),
        "alipay" to listOf("*.alipay.com"),
        "amap" to listOf("*.amap.com"),
        "didi" to listOf("*.didiglobal.com", "*.didichuxing.com"),
        "ctrip" to listOf("*.ctrip.com"),
        "fliggy" to listOf("*.fliggy.com"),
        "railway_12306" to listOf("*.12306.cn"),
        "wps" to listOf("*.wps.cn", "*.wps.com", "*.kdocs.cn"),
        "feishu" to listOf("*.feishu.cn"),
        "dingtalk" to listOf("*.dingtalk.com"),
        "tencent_meeting" to listOf("*.meeting.tencent.com"),
        "alicloud_drive" to listOf("*.aliyundrive.com", "*.alipan.com"),
        "quark" to listOf("*.quark.cn"),
        "xunlei" to listOf("*.xunlei.com"),
        "huawei" to listOf("*.huawei.com"),
        "xiaomi" to listOf("*.mi.com", "*.xiaomi.com"),
    )

    fun patterns(id: String): List<String> = catalog[id].orEmpty().toList()

    internal fun isKnownServiceLabel(label: String): Boolean =
        label.startsWith("service:") && label.removePrefix("service:") in catalog

    private val domainPart = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
    private fun index(suffix: Boolean): Map<String, Set<String>> {
        val result = HashMap<String, MutableSet<String>>()
        for ((id, patterns) in catalog) for (pattern in patterns) {
            if (pattern.startsWith("*.") == suffix)
                result.getOrPut(pattern.removePrefix("*.")) { HashSet() }.add(id)
        }
        return result
    }
    private val exact = index(false)
    private val suffixes = index(true)

    /** Most-specific exact/suffix match, ambiguous equal-specificity is unknown.
     * Input must already be a canonical DNS name, never a URL/IP. */
    fun serviceId(host: String): String? {
        if (host.length !in 1..253 || !host.contains('.') || host.split('.').any { !domainPart.matches(it) }
            || host.substringAfterLast('.').none { it in 'a'..'z' }) return null
        exact[host]?.let { return it.singleOrNull()?.let { id -> "service:$id" } }
        var domain = host
        while (domain.contains('.')) {
            suffixes[domain]?.let { return it.singleOrNull()?.let { id -> "service:$id" } }
            domain = domain.substringAfter('.')
        }
        return null
    }
    /** Go's upstream observed ledger is already grouped by registrable root.
     * A root may represent multiple services. Never label all root bytes as
     * one subdomain-specific service. Require covering suffix and no conflicting
     * exact/suffix descendants in this verified catalogue. */
    fun serviceIdForAggregatedRoot(root: String): String? {
        val owner = suffixes[root]?.singleOrNull() ?: return null
        for (mapping in listOf(exact, suffixes)) for ((domain, ids) in mapping) {
            if ((domain == root || domain.endsWith(".$root")) && ids != setOf(owner)) return null
        }
        return "service:$owner"
    }

}
