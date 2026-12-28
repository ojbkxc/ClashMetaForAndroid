package com.github.kr328.clash.core.util

import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.URL

fun parseInetSocketAddress(address: String): InetSocketAddress {
    val url = URL("https://$address")

    return InetSocketAddress(InetAddress.getByName(url.host), url.port)
}

/**
 * Parses the numeric socket addresses supplied by the TUN's native UID
 * resolver. Unlike URL parsing this does not create URLs or resolve hostnames.
 * The caller supplies a numeric-only parser (Android InetAddresses on API 29+).
 * IPv6 addresses, including scoped literals, must use Go's [host]:port form.
 */
inline fun parseNumericSocketAddress(
    address: String, parseNumericHost: (String) -> InetAddress,
): InetSocketAddress? {
    val separator = address.lastIndexOf(':')
    if (separator <= 0 || separator == address.lastIndex) return null
    val host = if (address[0] == '[') {
        if (separator <= 2 || address[separator - 1] != ']') return null
        address.substring(1, separator - 1).also { if (':' !in it) return null }
    } else {
        if (address.indexOf(':') != separator) return null
        address.substring(0, separator)
    }
    val portText = address.substring(separator + 1)
    if (portText.any { it !in '0'..'9' }) return null
    val port = portText.toIntOrNull()?.takeIf { it in 0..65535 } ?: return null

    // Numeric-only API is still authoritative for IP syntax. Reject hostnames
    // before invoking it, and never fall back to a DNS-capable resolver.
    if (':' !in host && host.any { it != '.' && it !in '0'..'9' }) return null
    return try {
        InetSocketAddress(parseNumericHost(host), port)
    } catch (_: IllegalArgumentException) {
        // An unparseable source or destination cannot safely identify an app.
        null
    }
}
