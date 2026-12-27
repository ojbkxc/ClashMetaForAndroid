package com.github.kr328.clash.v2board

import java.net.URI
import java.util.Locale

/** Canonical HTTPS origin. A matching hostname on a different port is not trusted. */
object PanelOrigin {
    fun of(raw: String?): String? {
        if (raw.isNullOrBlank() || raw != raw.trim() || '\\' in raw) return null
        val uri = runCatching { URI(raw) }.getOrNull() ?: return null
        val host = uri.host?.lowercase(Locale.ROOT) ?: return null
        if (!uri.scheme.equals("https", true) || uri.rawUserInfo != null ||
            uri.rawAuthority.endsWith(':') || (uri.port != -1 && uri.port !in 1..65535)) return null
        return "https://$host" + if (uri.port !in listOf(-1, 443)) ":${uri.port}" else ""
    }
    fun configuredBase(raw: String): String? {
        val uri = runCatching { URI(raw) }.getOrNull() ?: return null
        if (!uri.rawPath.orEmpty().let { it.isEmpty() || it == "/" } ||
            uri.rawQuery != null || uri.rawFragment != null) return null
        return of(raw)
    }
}
