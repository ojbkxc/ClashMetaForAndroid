package com.github.kr328.clash

import java.net.Inet6Address
import java.net.InetAddress
import java.util.Locale

/** Platform-independent, intentionally conservative validation of an observed public address. */
internal data class ExitIpResult(val address: String, val ipv6: Boolean, val country: String?, val measuredAt: Long) {
    companion object {
        fun parse(rawIp: String?, rawCountry: String?, measuredAt: Long): ExitIpResult? {
            val ip = rawIp?.takeIf { it.length in 1..45 && it == it.trim() } ?: return null
            val ipv6 = ':' in ip
            if (ipv6) {
                // Never resolve hostnames, scoped addresses, or IPv4-mapped forms.
                if ('.' in ip || !ip.all { it in "0123456789abcdefABCDEF:" }) return null
                val addr = runCatching { InetAddress.getByName(ip) }.getOrNull() as? Inet6Address ?: return null
                val b = addr.address.map { it.toInt() and 255 }
                if (b[0] !in 0x20..0x3f) return null
                // Discard special-purpose, transition and documentation blocks.
                if ((b[0] == 0x20 && b[1] == 0x01 &&
                        (b[2] < 2 || (b[2] == 0x0d && b[3] == 0xb8))) ||
                    (b[0] == 0x20 && b[1] == 0x02) ||
                    (b[0] == 0x3f && b[1] == 0xff && b[2] < 0x10)) return null
            } else {
                val fields = ip.split('.')
                if (fields.size != 4 || fields.any { it.length !in 1..3 ||
                        it.any { c -> c !in '0'..'9' } || (it.length > 1 && it[0] == '0') }) return null
                val octets = fields.map { it.toIntOrNull()?.takeIf { n -> n in 0..255 } ?: return null }
                val (a, b, c) = octets
                if (a in listOf(0, 10, 127) || a >= 224 ||
                    (a == 100 && b in 64..127) || (a == 169 && b == 254) ||
                    (a == 172 && b in 16..31) ||
                    (a == 192 && (b == 168 || b == 0 && c in listOf(0, 2) || b == 88 && c == 99)) ||
                    (a == 198 && (b in 18..19 || b == 51 && c == 100)) ||
                    (a == 203 && b == 0 && c == 113)) return null
            }
            val country = rawCountry?.uppercase(Locale.ROOT)?.takeIf {
                it.length == 2 && it.all { c -> c in 'A'..'Z' } &&
                    it in Locale.getISOCountries()
            }
            return ExitIpResult(ip, ipv6, country, measuredAt)
        }
    }
}
