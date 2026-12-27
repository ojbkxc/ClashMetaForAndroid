package com.github.kr328.clash.design.model

/** Account labels are sourced only from the current session, never a profile name. */
object HomeAccountPresentation {
    fun emailForDisplay(current: Boolean, email: String?): String? {
        if (!current) return null
        val value = email?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val at = value.indexOf('@')
        return value.takeIf {
            at > 0 && at < value.lastIndex && at == value.lastIndexOf('@') &&
                value.none { it.isWhitespace() || it.isISOControl() }
        }
    }

    fun profileRepeatsAccount(boundToAccount: Boolean, profileName: String?, email: String?): Boolean =
        boundToAccount && email != null && profileName?.trim()?.equals(email, ignoreCase = true) == true

    fun boundPlanName(boundToAccount: Boolean, confirmedPlan: String?, email: String?): String? =
        confirmedPlan?.trim()?.takeIf {
            boundToAccount && it.isNotEmpty() && it.none(Char::isISOControl) &&
                !profileRepeatsAccount(true, it, email)
        }

    // Only exact HTTP authorization errors from the account endpoints. Network/format
    // failures are not proof that credentials have expired.
    fun authorizationRejected(message: String?): Boolean =
        message in setOf("subscription:http:401", "subscription:http:403", "HTTP 401", "HTTP 403")
}
