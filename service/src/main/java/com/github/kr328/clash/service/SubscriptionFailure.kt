package com.github.kr328.clash.service

import android.content.Context

/** Never display an arbitrary backend exception, subscription URL, response, or stack trace. */
enum class SubscriptionFailure(val messageId: Int, val transient: Boolean = false) {
    Https(R.string.subscription_issue_https),
    Certificate(R.string.subscription_issue_cert),
    Authorization(R.string.subscription_issue_auth),
    NotSignedIn(R.string.subscription_issue_not_signed_in),
    NoSubscription(R.string.subscription_issue_empty),
    RustCredentials(R.string.subscription_issue_rust_credentials),
    RustProtocol(R.string.subscription_issue_rust_protocol),
    RustRules(R.string.subscription_issue_rust_rules),
    RustAppRoutes(R.string.subscription_issue_rust_app_routes),
    RustWebsiteRoutes(R.string.subscription_issue_rust_website_routes),
    RustProviders(R.string.subscription_issue_rust_providers),
    RustDns(R.string.subscription_issue_rust_dns),
    RustDnsEnable(R.string.subscription_issue_rust_dns_enable),
    RustDnsMode(R.string.subscription_issue_rust_dns_enhanced_mode),
    RustDnsRange(R.string.subscription_issue_rust_dns_fake_ip_range),
    RustDnsListen(R.string.subscription_issue_rust_dns_listen),
    RustDnsIpv6(R.string.subscription_issue_rust_dns_ipv6),
    RustDnsFilter(R.string.subscription_issue_rust_dns_filter),
    RustDnsNameserver(R.string.subscription_issue_rust_dns_nameserver),
    RustDnsDefaultNameserver(R.string.subscription_issue_rust_dns_default_nameserver),
    RustDnsProxyNameserver(R.string.subscription_issue_rust_dns_proxy_server_nameserver),
    RustDnsPolicy(R.string.subscription_issue_rust_dns_policy),
    RustOptions(R.string.subscription_issue_rust_options),
    RustFormat(R.string.subscription_issue_rust_format),
    RustGeo(R.string.subscription_issue_rust_geo),
    RustLoader(R.string.subscription_issue_rust_loader),
    RustCore(R.string.subscription_issue_rust_core),
    Gone(R.string.subscription_issue_link),
    Busy(R.string.subscription_issue_busy, true),
    Offline(R.string.subscription_issue_network, true),
    Format(R.string.subscription_issue_format),
    PanelResponse(R.string.subscription_issue_panel_response),
    Storage(R.string.subscription_issue_storage),
    StorageRecovery(R.string.subscription_issue_storage_recovery),
    Changed(R.string.subscription_issue_changed),
    Draft(R.string.subscription_issue_draft),
    Unknown(R.string.subscription_issue_unknown);

    val rustCompatibility: Boolean get() = this in setOf(
        RustCredentials, RustProtocol, RustRules, RustAppRoutes, RustWebsiteRoutes, RustProviders,
        RustDns, RustDnsEnable, RustDnsMode, RustDnsRange, RustDnsListen, RustDnsIpv6, RustDnsFilter,
        RustDnsNameserver, RustDnsDefaultNameserver, RustDnsProxyNameserver, RustDnsPolicy,
        RustOptions, RustFormat, RustGeo, RustLoader, RustCore
    )

    /** Keep a disabled schedule disabled; permanent failures retry on the normal interval. */
    fun retryDelay(interval: Long, attempt: Int): Long? {
        val minimum = 15L * 60 * 1000
        if (interval < minimum) return null
        return if (transient) minOf(interval, minimum shl (attempt.coerceIn(1, 11) - 1)) else interval
    }

    companion object {
        private val nodeError = Regex(
            "subscription:node:([1-9][0-9]{0,3}):(hysteria2|hysteria|anytls|vless|vmess|trojan|ssr|ss|tuic|http|socks5|unknown):" +
                "(missing-auth|missing-reality-key|invalid-reality|invalid-endpoint|invalid-parameters|unsupported-format)"
        )

        private val rustNodeError = Regex(
            "subscription:rust:node:([1-9][0-9]{0,3}):(hysteria2|anytls|http|socks5|unknown):" +
                "(invalid-endpoint|invalid-parameters|unsupported-format)"
        )

        data class NodeIssue(val index: Int, val protocol: String, val reasonId: Int)

        /** Strictly parse only the native bridge's finite code alphabet. */
        fun nodeIssue(error: Throwable?): NodeIssue? {
            val message = error?.message ?: return null
            if (message.length > 90) return null
            val match = nodeError.matchEntire(message) ?: rustNodeError.matchEntire(message) ?: return null
            val index = match.groupValues[1].toIntOrNull()?.takeIf { it in 1..4096 } ?: return null
            val protocol = when (match.groupValues[2]) {
                "hysteria2" -> "HY2"
                "hysteria" -> "Hysteria"
                "anytls" -> "AnyTLS"
                "vless" -> "VLESS"
                "vmess" -> "VMess"
                "trojan" -> "Trojan"
                "ssr" -> "SSR"
                "ss" -> "SS"
                "tuic" -> "TUIC"
                "http" -> "HTTP"
                "socks5" -> "SOCKS5"
                else -> ""
            }
            val reasonId = when (match.groupValues[3]) {
                "missing-auth" -> R.string.subscription_node_missing_auth
                "missing-reality-key" -> R.string.subscription_node_missing_reality_key
                "invalid-reality" -> R.string.subscription_node_invalid_reality
                "invalid-endpoint" -> R.string.subscription_node_invalid_endpoint
                "unsupported-format" -> R.string.subscription_node_unsupported
                else -> R.string.subscription_node_invalid_parameters
            }
            return NodeIssue(index, protocol, reasonId)
        }

        fun message(context: Context, error: Throwable?): String {
            val node = nodeIssue(error) ?: return context.getString(from(error).messageId)
            val protocol = node.protocol.ifEmpty { context.getString(R.string.subscription_node_unknown_protocol) }
            return context.getString(R.string.subscription_node_issue, node.index, protocol, context.getString(node.reasonId))
        }

        fun from(error: Throwable?): SubscriptionFailure {
            val msg = error?.message ?: return Unknown
            if (nodeIssue(error) != null) return if (msg.startsWith("subscription:rust:node:")) RustFormat else Format
            return when (msg) {
                "subscription:https" -> Https
                "panel:not_authenticated", "Not logged in" -> NotSignedIn
                "subscription:empty", "Subscribe URL is empty" -> NoSubscription
                "subscription:rust:credentials" -> RustCredentials
                "subscription:rust:protocol" -> RustProtocol
                "subscription:rust:rules" -> RustRules
                "subscription:rust:app-routes" -> RustAppRoutes
                "subscription:rust:website-routes" -> RustWebsiteRoutes
                "subscription:rust:providers" -> RustProviders
                "subscription:rust:dns" -> RustDns
                "subscription:rust:dns:enable" -> RustDnsEnable
                "subscription:rust:dns:enhanced-mode" -> RustDnsMode
                "subscription:rust:dns:fake-ip-range" -> RustDnsRange
                "subscription:rust:dns:listen" -> RustDnsListen
                "subscription:rust:dns:ipv6" -> RustDnsIpv6
                "subscription:rust:dns:filter" -> RustDnsFilter
                "subscription:rust:dns:nameserver" -> RustDnsNameserver
                "subscription:rust:dns:default-nameserver" -> RustDnsDefaultNameserver
                "subscription:rust:dns:proxy-server-nameserver" -> RustDnsProxyNameserver
                "subscription:rust:dns:policy" -> RustDnsPolicy
                "subscription:rust:options" -> RustOptions
                "subscription:rust:format" -> RustFormat
                "subscription:rust:geo" -> RustGeo
                "subscription:rust:loader" -> RustLoader
                "subscription:rust:core" -> RustCore
                "subscription:cert" -> Certificate
                "subscription:network" -> Offline
                "subscription:invalid", "Invalid subscription URL", "Unsupported subscription URL scheme" -> Format
                "panel:html", "panel:invalid" -> PanelResponse
                "subscription:storage" -> Storage
                "subscription:storage:recovery" -> StorageRecovery
                "subscription:changed", "Account changed" -> Changed
                "subscription:draft" -> Draft
                else -> {
                    val code = if (msg.startsWith("subscription:http:")) msg.removePrefix("subscription:http:").toIntOrNull() else null
                    when (code ?: 0) {
                        401, 403 -> Authorization
                        404, 410 -> Gone
                        408, 425, 429, in 500..599 -> Busy
                        else -> Unknown
                    }
                }
            }
        }
    }
}
