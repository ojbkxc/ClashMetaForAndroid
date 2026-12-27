package com.github.kr328.clash.design.model

import java.text.Normalizer
import java.util.Locale

/** A directory of actual visible groups. The label is not evidence of effective domain routing. */
enum class RoutePurpose {
    Google, AI, Streaming, Social, Domestic, Other;

    data class Directory(val sections: Map<RoutePurpose, List<Int>>, val missingFeatured: List<RoutePurpose>)

    companion object {
        private val decoration = Regex("^[\\s\\p{So}\\p{Sk}\\uFE0F\\u200D]+|[\\s\\p{So}\\p{Sk}\\uFE0F\\u200D]+$")
        private val spacing = Regex("[\\s_-]+")
        private val aliases = mapOf(
            Google to setOf("google", "google services", "google 服务", "google服务", "google 服務", "google服務", "谷歌", "谷歌服务", "谷歌服務"),
            AI to setOf("ai", "ai services", "ai 服务", "ai服务", "ai 服務", "ai服務", "人工智能", "人工智慧",
                "openai", "open ai", "chatgpt", "chat gpt", "anthropic", "claude"),
            Streaming to setOf("streaming", "streaming media", "global media", "流媒体", "流媒體", "串流媒體",
                "国外媒体", "國外媒體", "全球媒体", "全球媒體", "国际媒体", "國際媒體", "netflix", "disney+"),
            Social to setOf("social", "social media", "社交", "社交媒体", "社交媒體", "telegram", "whatsapp", "facebook", "instagram", "discord"),
            Domestic to setOf("domestic services", "cn services", "国内服务", "國內服務", "国内流量", "國內流量", "中国大陆", "中國大陸"),
        )

        fun directory(groups: List<String>, selectable: Set<String>): Directory {
            val classified = groups.indices.groupBy { of(groups[it], groups[it] in selectable) }
            val sections = values().mapNotNull { purpose ->
                classified[purpose]?.takeIf { it.isNotEmpty() }?.let { purpose to it }
            }.toMap()
            val missing = listOf(Google, AI, Streaming).filterNot { it in sections }
            return Directory(sections, missing)
        }

        fun of(name: String, selectable: Boolean): RoutePurpose {
            if (!selectable) return Other
            val normalized = Normalizer.normalize(name, Normalizer.Form.NFKC)
                .replace(decoration, "").lowercase(Locale.ROOT).replace(spacing, " ")
            return aliases.entries.singleOrNull { normalized in it.value }?.key ?: Other
        }
    }
}
