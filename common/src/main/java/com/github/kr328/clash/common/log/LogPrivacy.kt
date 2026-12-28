package com.github.kr328.clash.common.log

/** Never expose authentication material in saved, copied or displayed diagnostic lines. */
object LogPrivacy {
    private val urls = Regex("""(?i)https?://[^\s"<>]+""")
    private val proxyLinks = Regex("""(?i)(?:ssr?|vmess|vless|trojan|hysteria2?|hy2|anytls|tuic|socks5?)://[^\s"<>]+""")
    private val emails = Regex("""[\w.%+_-]+@[\w.-]+\.[A-Za-z]{2,}""")
    private val secret = Regex("""(?i)(["']?\b(?:authorization|proxy-authorization|auth_data|credentials|auth|auth-str|token|access_token|refresh_token|api[_-]?key|password|passwd|uuid|private[_-]key|secret|cookie|set-cookie)\b["']?\s*[:=]\s*)(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|(?:bearer|basic)\s+[^\s,;]+|[^\s,;]+)""")
    private val bearer = Regex("""(?i)\b(?:bearer|basic)\s+[A-Za-z0-9+/_.=:-]+""")
    private val jwt = Regex("""\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b""")
    private val opaqueAuth = Regex("""(?im)(["']?\bauth_data\b["']?\s*[:=]\s*)[^\r\n]*""")
    private val structuredAuth = Regex("""(?i)(["']?\b(?:auth_data|authorization|credentials|auth)\b["']?\s*[:=]\s*)[\[{][^\r\n]*""")
    private val cookie = Regex("""(?im)\b(?:set-cookie|cookie)\s*:\s*[^\r\n]*""")
    fun redact(message: String): String {
        val safeUrls = urls.replace(message) { match ->
            // Preserve the diagnostic HTTP origin, but never URI credentials,
            // paths (often contain subscription keys), queries or fragments.
            val uri = runCatching { java.net.URI(match.value) }.getOrNull()
            if (uri != null && uri.scheme.lowercase(java.util.Locale.ROOT) in setOf("http", "https") && uri.host != null) {
                val origin = "${uri.scheme}://${uri.host}" + if (uri.port >= 0) ":${uri.port}" else ""
                origin + if (uri.rawPath.isNullOrEmpty() && uri.rawQuery == null && uri.rawFragment == null && uri.rawUserInfo == null) "" else "/***"
            } else "[URL]"
        }
        return redactSecrets(safeUrls)
    }

    fun redactSecrets(message: String): String {
        // SyncLog masks HTTP hosts separately and calls this entry point directly.
        val withoutLinks = if ("://" in message) proxyLinks.replace(message, "[URL]") else message
        val safe = opaqueAuth.replace(structuredAuth.replace(cookie.replace(withoutLinks, "cookie: ***")) { it.groupValues[1] + "***" }) { it.groupValues[1] + "***" }
        val noSecrets = secret.replace(safe) { it.groupValues[1] + "***" }
        return jwt.replace(bearer.replace(emails.replace(noSecrets, "***@***"), "***"), "***")
    }
}
