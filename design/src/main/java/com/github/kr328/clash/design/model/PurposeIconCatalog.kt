package com.github.kr328.clash.design.model

import androidx.annotation.DrawableRes
import com.github.kr328.clash.design.R

/** Offline decoration only. A logo never grants a website any routing policy. */
object PurposeIconCatalog {
    enum class Style { Mono, Logo, Tile }

    class Artwork internal constructor(@DrawableRes val drawable: Int, val style: Style)

    private fun mono(@DrawableRes id: Int) = Artwork(id, Style.Mono)
    private fun logo(@DrawableRes id: Int) = Artwork(id, Style.Logo)
    private fun tile(@DrawableRes id: Int) = Artwork(id, Style.Tile)

    private val website = mono(R.drawable.ic_purpose_website)
    private val services = LocalPurposeKind.values().associateWith { kind ->
        when (kind) {
            LocalPurposeKind.Google -> tile(R.drawable.ic_purpose_google)
            LocalPurposeKind.AI -> mono(R.drawable.ic_purpose_ai)
            LocalPurposeKind.Streaming -> mono(R.drawable.ic_purpose_video)
            LocalPurposeKind.Bilibili -> logo(R.drawable.ic_purpose_bilibili)
            LocalPurposeKind.Douyin -> tile(R.drawable.ic_purpose_douyin)
            LocalPurposeKind.Baidu -> tile(R.drawable.ic_purpose_baidu)
            LocalPurposeKind.TencentVideo -> tile(R.drawable.ic_purpose_tencent_video)
            LocalPurposeKind.TencentSocial -> tile(R.drawable.ic_purpose_tencent_social)
            LocalPurposeKind.Hongguo -> tile(R.drawable.ic_purpose_hongguo)
            LocalPurposeKind.DeepSeek -> tile(R.drawable.ic_purpose_deepseek)
            LocalPurposeKind.Alibaba -> tile(R.drawable.ic_purpose_alibaba)
            LocalPurposeKind.Iqiyi -> tile(R.drawable.ic_purpose_iqiyi)
            LocalPurposeKind.Youku -> tile(R.drawable.ic_purpose_youku)
            LocalPurposeKind.Migu -> logo(R.drawable.ic_purpose_migu)
            LocalPurposeKind.Netease -> tile(R.drawable.ic_purpose_netease)
            LocalPurposeKind.Xiaohongshu -> tile(R.drawable.ic_purpose_xiaohongshu)
            LocalPurposeKind.Microsoft -> logo(R.drawable.ic_purpose_microsoft)
            LocalPurposeKind.Apple -> tile(R.drawable.ic_purpose_apple)
            LocalPurposeKind.GitHub -> tile(R.drawable.ic_purpose_github)
            LocalPurposeKind.GitLab -> logo(R.drawable.ic_purpose_gitlab)
            LocalPurposeKind.HuggingFace -> logo(R.drawable.ic_purpose_huggingface)
            LocalPurposeKind.Perplexity -> tile(R.drawable.ic_purpose_perplexity)
            LocalPurposeKind.Grok -> tile(R.drawable.ic_purpose_grok)
            LocalPurposeKind.Mistral -> tile(R.drawable.ic_purpose_mistral)
            LocalPurposeKind.Poe -> tile(R.drawable.ic_purpose_poe)
            LocalPurposeKind.Cursor -> tile(R.drawable.ic_purpose_cursor)
            LocalPurposeKind.Telegram -> tile(R.drawable.ic_purpose_telegram)
            LocalPurposeKind.WhatsApp -> tile(R.drawable.ic_purpose_whatsapp)
            LocalPurposeKind.Facebook -> tile(R.drawable.ic_purpose_facebook)
            LocalPurposeKind.Instagram -> tile(R.drawable.ic_purpose_instagram)
            LocalPurposeKind.X -> tile(R.drawable.ic_purpose_x_twitter)
            LocalPurposeKind.Reddit -> tile(R.drawable.ic_purpose_reddit)
            LocalPurposeKind.Discord -> tile(R.drawable.ic_purpose_discord)
            LocalPurposeKind.Signal -> tile(R.drawable.ic_purpose_signal)
            LocalPurposeKind.LinkedIn -> tile(R.drawable.ic_purpose_linkedin)
            LocalPurposeKind.TikTok -> tile(R.drawable.ic_purpose_tiktok)
            LocalPurposeKind.Spotify -> tile(R.drawable.ic_purpose_spotify)
            LocalPurposeKind.Twitch -> tile(R.drawable.ic_purpose_twitch)
            LocalPurposeKind.PrimeVideo -> tile(R.drawable.ic_purpose_prime_video)
            LocalPurposeKind.HboMax -> tile(R.drawable.ic_purpose_hbo_max)
            LocalPurposeKind.Hulu -> tile(R.drawable.ic_purpose_hulu)
            LocalPurposeKind.Steam -> tile(R.drawable.ic_purpose_steam)
            LocalPurposeKind.Epic -> logo(R.drawable.ic_purpose_epic)
            LocalPurposeKind.Xbox -> tile(R.drawable.ic_purpose_xbox)
            LocalPurposeKind.PlayStation -> tile(R.drawable.ic_purpose_playstation)
            LocalPurposeKind.Nintendo -> tile(R.drawable.ic_purpose_nintendo)
            LocalPurposeKind.Zoom -> tile(R.drawable.ic_purpose_zoom)
            LocalPurposeKind.Slack -> tile(R.drawable.ic_purpose_slack)
            LocalPurposeKind.Notion -> tile(R.drawable.ic_purpose_notion)
            LocalPurposeKind.Dropbox -> tile(R.drawable.ic_purpose_dropbox)
            LocalPurposeKind.Amazon -> tile(R.drawable.ic_purpose_amazon)
            LocalPurposeKind.Ebay -> tile(R.drawable.ic_purpose_ebay)
            LocalPurposeKind.PayPal -> tile(R.drawable.ic_purpose_paypal)
            LocalPurposeKind.Wikipedia -> tile(R.drawable.ic_purpose_wikipedia)
            LocalPurposeKind.Qwen -> tile(R.drawable.ic_purpose_qwen)
            LocalPurposeKind.Kimi -> tile(R.drawable.ic_purpose_kimi)
            LocalPurposeKind.Doubao -> tile(R.drawable.ic_purpose_doubao)
            LocalPurposeKind.Yuanbao -> tile(R.drawable.ic_purpose_yuanbao)
            LocalPurposeKind.Zhipu -> logo(R.drawable.ic_purpose_zhipu)
            LocalPurposeKind.Kuaishou -> tile(R.drawable.ic_purpose_kuaishou)
            LocalPurposeKind.Weibo -> tile(R.drawable.ic_purpose_weibo)
            LocalPurposeKind.Zhihu -> tile(R.drawable.ic_purpose_zhihu)
            LocalPurposeKind.Douban -> tile(R.drawable.ic_purpose_douban)
            LocalPurposeKind.MangoTV -> logo(R.drawable.ic_purpose_mango_tv)
            LocalPurposeKind.QQMusic -> tile(R.drawable.ic_purpose_qq_music)
            LocalPurposeKind.Kugou -> tile(R.drawable.ic_purpose_kugou)
            LocalPurposeKind.Kuwo -> tile(R.drawable.ic_purpose_kuwo)
            LocalPurposeKind.Jd -> tile(R.drawable.ic_purpose_jd)
            LocalPurposeKind.Pinduoduo -> tile(R.drawable.ic_purpose_pinduoduo)
            LocalPurposeKind.Meituan -> tile(R.drawable.ic_purpose_meituan)
            LocalPurposeKind.Eleme -> tile(R.drawable.ic_purpose_eleme)
            LocalPurposeKind.Alipay -> tile(R.drawable.ic_purpose_alipay)
            LocalPurposeKind.Amap -> tile(R.drawable.ic_purpose_amap)
            LocalPurposeKind.Didi -> tile(R.drawable.ic_purpose_didi)
            LocalPurposeKind.Ctrip -> tile(R.drawable.ic_purpose_ctrip)
            LocalPurposeKind.Fliggy -> tile(R.drawable.ic_purpose_fliggy)
            LocalPurposeKind.Railway -> tile(R.drawable.ic_purpose_railway_12306)
            LocalPurposeKind.Wps -> tile(R.drawable.ic_purpose_wps)
            LocalPurposeKind.Feishu -> tile(R.drawable.ic_purpose_feishu)
            LocalPurposeKind.Dingtalk -> tile(R.drawable.ic_purpose_dingtalk)
            LocalPurposeKind.TencentMeeting -> tile(R.drawable.ic_purpose_tencent_meeting)
            LocalPurposeKind.AliDrive -> tile(R.drawable.ic_purpose_alicloud_drive)
            LocalPurposeKind.Quark -> tile(R.drawable.ic_purpose_quark)
            LocalPurposeKind.Xunlei -> tile(R.drawable.ic_purpose_xunlei)
            LocalPurposeKind.Huawei -> logo(R.drawable.ic_purpose_huawei)
            LocalPurposeKind.Xiaomi -> tile(R.drawable.ic_purpose_xiaomi)
            LocalPurposeKind.OpenAI -> tile(R.drawable.ic_purpose_openai)
            LocalPurposeKind.Claude -> tile(R.drawable.ic_purpose_claude)
            LocalPurposeKind.Gemini -> logo(R.drawable.ic_purpose_gemini)
            LocalPurposeKind.YouTube -> tile(R.drawable.ic_purpose_youtube)
            LocalPurposeKind.Netflix -> tile(R.drawable.ic_purpose_netflix)
            LocalPurposeKind.DisneyPlus -> tile(R.drawable.ic_purpose_disneyplus)
        }
    }

    private val sites by lazy {
        buildMap {
            for ((kind, artwork) in services) {
                for (pattern in LocalPurposeDomains.patterns(kind)) put(pattern, artwork)
            }
            // A single service row can cover multiple products with different icons.
            put("mail.google.com", tile(R.drawable.ic_purpose_gmail))
            put("maps.google.com", tile(R.drawable.ic_purpose_maps))
            put("drive.google.com", tile(R.drawable.ic_purpose_drive))
            put("play.google.com", logo(R.drawable.ic_purpose_play))
            put("*.outlook.com", tile(R.drawable.ic_purpose_outlook))
            put("*.icloud.com", tile(R.drawable.ic_purpose_icloud))
            put("*.im.qq.com", tile(R.drawable.ic_purpose_qq))
            put("*.qzone.qq.com", tile(R.drawable.ic_purpose_qzone))
            put("*.taobao.com", tile(R.drawable.ic_purpose_taobao))
            put("*.tmall.com", tile(R.drawable.ic_purpose_tmall))
            put("*.1688.com", tile(R.drawable.ic_purpose_market_1688))
            put("*.dianping.com", tile(R.drawable.ic_purpose_dianping))
        }
    }

    fun resolve(purpose: LocalPurposeKind?, routeId: String): Artwork {
        if (purpose != null) return services.getValue(purpose)
        LocalPurposeWebsites.find(routeId)?.let { return it.artwork }
        val host = CustomWebsiteRoute.host(routeId) ?: return website
        // Only canonical IDs, exact hosts and explicitly declared domain suffixes.
        // Never use substring search or the user-visible title for brand identity.
        sites[host]?.let { return it }
        var suffix = host
        while (suffix.isNotEmpty()) {
            sites["*.$suffix"]?.let { return it }
            suffix = suffix.substringAfter('.', "")
        }
        return website
    }
}
