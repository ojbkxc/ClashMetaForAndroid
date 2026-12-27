package com.github.kr328.clash.common.util

import java.net.URI

/** The manual import form and the profile editor must accept the same kinds of subscription links. */
fun isHttpsSubscriptionLink(value: String): Boolean {
    val uri = runCatching { URI(value.trim()) }.getOrNull() ?: return false
    return uri.scheme.equals("https", ignoreCase = true) && uri.rawUserInfo == null &&
        !uri.host.isNullOrBlank() && uri.rawAuthority?.endsWith(":") == false &&
        (uri.port == -1 || uri.port in 1..65535)
}
