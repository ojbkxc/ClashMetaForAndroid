package com.github.kr328.clash.v2board

import java.net.URI

/** Explicit, reviewed frontend/API pairs. Never learn a credential destination from web content. */
object PanelEndpoints {
    const val LXSEEK_FRONTEND = "https://jc.lxseek.com"
    const val LXSEEK_API = "https://cdn.lxseek.link"

    const val DEFAULT_BINDINGS = "$LXSEEK_FRONTEND=$LXSEEK_API"
    @Volatile private var bindings: Map<String, String>? = parseBindings(DEFAULT_BINDINGS)

    /** Inputs come only from packaged or app-private configuration, not from page JavaScript. */
    internal fun configure(raw: String) {
        bindings = parseBindings(raw)
    }

    internal fun parseBindings(raw: String): Map<String, String>? {
        if (raw.isBlank()) return emptyMap()
        val result = linkedMapOf<String, String>()
        for (entry in raw.split(',')) {
            val sides = entry.split('=')
            if (sides.size != 2) return null
            val frontend = PanelOrigin.configuredBase(sides[0].trim()) ?: return null
            val api = PanelOrigin.configuredBase(sides[1].trim()) ?: return null
            if (result.containsKey(frontend)) return null
            result[frontend] = api
        }
        return result.toMap()
    }

    fun apiFor(frontend: String): String? = resolveApi(frontend, bindings)

    internal fun resolveApi(frontend: String, configured: Map<String, String>?): String? {
        if (configured == null || PanelOrigin.configuredBase(frontend) != frontend) return null
        return configured[frontend] ?: frontend
    }

    /**
     * Display-only reverse lookup for a manually imported HTTPS subscription.
     * Never fetch a URL, change its destination, or infer credential authority.
     * Multiple frontends sharing an API are ambiguous; keep the real source name.
     */
    fun subscriptionPanelHost(url: String): String? = subscriptionPanelHost(url, bindings)

    internal fun subscriptionPanelHost(url: String, configured: Map<String, String>?): String? {
        val origin = PanelOrigin.of(url.trim()) ?: return null
        val frontend = configured?.entries
            ?.filter { (panel, api) -> api == origin && panel != api }
            ?.singleOrNull()?.key ?: return null
        return runCatching { URI(frontend).host }.getOrNull()
    }

    fun isBound(frontend: String, api: String): Boolean =
        apiFor(frontend) == api && PanelOrigin.configuredBase(api) == api

    fun allowsPage(frontend: String, url: String?): Boolean =
        PanelOrigin.of(url) == frontend && apiFor(frontend) != null

    /** The API host is not a page, script host or bridge origin. Only its API path is allowed. */
    fun allowsResource(frontend: String, url: String?): Boolean {
        if (allowsPage(frontend, url)) return true
        val api = apiFor(frontend) ?: return false
        if (api == frontend || PanelOrigin.of(url) != api) return false
        val path = runCatching { URI(requireNotNull(url)).rawPath }.getOrNull() ?: return false
        return path.startsWith("/api/v1/") && !path.contains("..") && !path.contains('%')
    }
}
