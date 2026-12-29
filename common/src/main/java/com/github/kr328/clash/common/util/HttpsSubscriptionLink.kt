package com.github.kr328.clash.common.util

import java.net.URI
import java.net.URLDecoder

/** The manual import form and the profile editor must accept the same kinds of subscription links. */
fun isHttpsSubscriptionLink(value: String): Boolean {
    val uri = runCatching { URI(value.trim()) }.getOrNull() ?: return false
    return uri.scheme.equals("https", ignoreCase = true) && uri.rawUserInfo == null &&
        !uri.host.isNullOrBlank() && uri.rawAuthority?.endsWith(":") == false &&
        (uri.port == -1 || uri.port in 1..65535)
}

/** Resolve a pasted installer link without visiting a third-party converter.
 * Only the single, explicitly encoded HTTPS source is returned. Do not claim
 * other apps' URL schemes or trust wrapper names, credentials or update settings.
 */
fun normalizePastedSubscriptionLink(value: String): String? {
    val text = value.trim()
    if (text.any(Char::isISOControl)) return null
    if (isHttpsSubscriptionLink(text)) return text
    if (text.length > 16_384) return null
    fun validatedSource(source: String): String? =
        source.takeIf { it == it.trim() && it.none { ch -> ch.isISOControl() || ch == '\ufffd' } && isHttpsSubscriptionLink(it) }
    // Outline dynamic access keys point to the same HTTPS source.
    if (text.startsWith("ssconf://", ignoreCase = true)) {
        val source = "https://" + text.substringAfter("://").substringBefore('#')
        return validatedSource(source)
    }
    // The documented Hiddify wrapper embeds the raw HTTPS URL as its path.
    // Strip only the outer display-name fragment, not source query bytes.
    val hiddifyPrefix = "hiddify://import/"
    if (text.startsWith(hiddifyPrefix, ignoreCase = true)) {
        val source = text.substring(hiddifyPrefix.length).substringBefore('#')
        return validatedSource(source)
    }
    val uri = runCatching { URI(text) }.getOrNull() ?: return null
    val scheme = uri.scheme?.lowercase(java.util.Locale.ROOT) ?: return null
    val host = uri.host?.lowercase(java.util.Locale.ROOT) ?: return null
    val expectedHosts = when (scheme) {
        "clash", "clashmeta", "flclash", "v2ray", "v2rayn", "v2rayng" -> setOf("install-config")
        "sing-box" -> setOf("import-remote-profile")
        "hiddify" -> setOf("install-config", "install-sub")
        else -> return null
    }
    if (host !in expectedHosts || !uri.rawAuthority.equals(host, ignoreCase = true) ||
        uri.rawUserInfo != null || uri.port != -1 || !uri.rawPath.isNullOrEmpty() ||
        (uri.rawFragment != null && scheme !in setOf("sing-box", "hiddify"))) return null
    val rawQuery = uri.rawQuery ?: return null
    val fields = runCatching {
        rawQuery.split('&').map { field ->
            val pair = field.split('=', limit = 2)
            require(pair.size == 2)
            URLDecoder.decode(pair[0], "UTF-8") to URLDecoder.decode(pair[1], "UTF-8")
        }
    }.getOrNull() ?: return null
    // Never accept duplicate url keys, nested wrappers, or an alternate file
    // import. Ignore untrusted optional display/interval parameters.
    val sources = fields.filter { it.first == "url" }
    if (sources.size != 1 || fields.any { it.first == "type" && !it.second.equals("url", ignoreCase = true) }) return null
    val source = sources.single().second
    return validatedSource(source)
}
