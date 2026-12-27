package com.github.kr328.clash.v2board

/** HTTP status alone says nothing about an API response (CDN pages often return 200). */
internal enum class PanelResponseKind { JsonObject, HtmlPage, Invalid;
    companion object {
        fun balance(raw: Any?): Int? {
            val value = when (raw) {
                is Byte, is Short, is Int, is Long -> (raw as Number).toLong()
                is String -> raw.toLongOrNull()
                else -> null
            } ?: return null
            return value.takeIf { it in 0..Int.MAX_VALUE.toLong() }?.toInt()
        }
        fun classify(contentType: String?, payload: String): PanelResponseKind {
            val mime = contentType.orEmpty().substringBefore(';').trim().lowercase(java.util.Locale.ROOT)
            val first = payload.trimStart { it.isWhitespace() || it == '\uFEFF' }
            return when {
                mime == "text/html" || mime == "application/xhtml+xml" || first.startsWith('<') -> HtmlPage
                first.startsWith('{') -> JsonObject // Android JSON parser must still validate the envelope and data.
                else -> Invalid
            }
        }
    }
}
