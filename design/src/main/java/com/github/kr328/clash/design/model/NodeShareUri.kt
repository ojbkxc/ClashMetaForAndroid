package com.github.kr328.clash.design.model

import java.net.URI

/** Service currently supports only these exact lossless, independent node URI formats. */
object NodeShareUri {
    fun valid(value: String): Boolean {
        if (value.isBlank() || value.length > 32768 || value.any { it.isISOControl() }) return false
        return runCatching {
            val uri = URI(value)
            uri.scheme in setOf("vless", "hysteria2", "anytls") &&
                !uri.host.isNullOrBlank() && uri.port in 1..65535 && !uri.rawUserInfo.isNullOrBlank()
        }.getOrDefault(false)
    }
}
