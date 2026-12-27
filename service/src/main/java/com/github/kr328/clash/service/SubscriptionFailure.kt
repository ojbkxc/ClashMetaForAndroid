package com.github.kr328.clash.service

/** Never display an arbitrary backend exception, subscription URL, response, or stack trace. */
enum class SubscriptionFailure(val messageId: Int, val transient: Boolean = false) {
    Https(R.string.subscription_issue_https),
    Certificate(R.string.subscription_issue_cert),
    Authorization(R.string.subscription_issue_auth),
    Gone(R.string.subscription_issue_link),
    Busy(R.string.subscription_issue_busy, true),
    Offline(R.string.subscription_issue_network, true),
    Format(R.string.subscription_issue_format),
    PanelResponse(R.string.subscription_issue_panel_response),
    Storage(R.string.subscription_issue_storage),
    Changed(R.string.subscription_issue_changed),
    Draft(R.string.subscription_issue_draft),
    Unknown(R.string.subscription_issue_unknown);

    /** Keep a disabled schedule disabled; permanent failures retry on the normal interval. */
    fun retryDelay(interval: Long, attempt: Int): Long? {
        val minimum = 15L * 60 * 1000
        if (interval < minimum) return null
        return if (transient) minOf(interval, minimum shl (attempt.coerceIn(1, 11) - 1)) else interval
    }

    companion object {
        fun from(error: Throwable?): SubscriptionFailure {
            val msg = error?.message ?: return Unknown
            return when (msg) {
                "subscription:https" -> Https
                "subscription:cert" -> Certificate
                "subscription:network" -> Offline
                "subscription:invalid", "Invalid subscription URL", "Unsupported subscription URL scheme" -> Format
                "panel:html", "panel:invalid" -> PanelResponse
                "subscription:storage" -> Storage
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
