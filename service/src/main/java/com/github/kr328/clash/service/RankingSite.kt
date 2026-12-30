package com.github.kr328.clash.service

import okhttp3.HttpUrl

/** Use the bundled public suffix list, including private suffixes. Never resolve a host. */
internal fun rankingSite(host: String): String {
    if (':' in host || '.' !in host || host.all { it.isDigit() || it == '.' }) return host
    return try {
        HttpUrl.Builder().scheme("https").host(host).build().topPrivateDomain() ?: host
    } catch (_: IllegalArgumentException) {
        host
    }
}
