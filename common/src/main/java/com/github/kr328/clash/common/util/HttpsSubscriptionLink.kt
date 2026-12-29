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
    val uri = runCatching { URI(text) }.getOrNull() ?: return null
    if (!setOf("clash", "clashmeta", "flclash").any { it.equals(uri.scheme, ignoreCase = true) } ||
        !uri.host.equals("install-config", ignoreCase = true) ||
        !uri.rawAuthority.equals("install-config", ignoreCase = true) || uri.rawUserInfo != null ||
        uri.port != -1 || !uri.rawPath.isNullOrEmpty() || uri.rawFragment != null) return null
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
    if (source != source.trim() || source.any { it.isISOControl() || it == '\ufffd' }) return null
    return source.takeIf(::isHttpsSubscriptionLink)
}
