package com.github.kr328.clash.design.model

import java.net.URI
import java.net.URLDecoder

/** Conservative admission for QR payloads from our lossless node-share encoder.
 * This is not a config parser; the original link must still pass the existing
 * native normalization and the selected engine's validation before commit. */
object NodeShareImport {
    enum class Protocol { Vless, Hy2, AnyTls }
    private val uuid = Regex("[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
    private val host = Regex("(?:[a-zA-Z0-9.-]+|\\[[a-fA-F0-9:.]+\\])")

    fun protocol(raw: String): Protocol? {
        if (raw.length !in 1..1800 || raw.any { it.code !in 33..126 } || !NodeShareUri.valid(raw))
            return null
        return runCatching {
            val uri = URI(raw)
            // The current exporter uses userinfo-only auth, an explicit
            // canonical port, no path, and the fixed privacy-safe label.
            val user = uri.rawUserInfo ?: return null
            if (':' in user || uri.rawPath.orEmpty().isNotEmpty() ||
                uri.rawFragment != "Shared%20node" || !host.matches(uri.host) ||
                !uri.rawAuthority.endsWith(":${uri.port}")) return null
            if (uri.userInfo.isNullOrBlank() || uri.userInfo.any(Char::isISOControl)) return null
            val params = linkedMapOf<String,String>()
            uri.rawQuery?.split('&')?.forEach { pair ->
                val key = pair.substringBefore('=')
                if (!pair.contains('=') || key.isEmpty() || params.containsKey(key)) return null
                val value = URLDecoder.decode(pair.substringAfter('='), "UTF-8")
                if (value.any(Char::isISOControl) || (value.isEmpty() && key != "sid")) return null
                params[key] = value
            }
            val allowed = when (uri.scheme) {
                "hysteria2" -> setOf("sni","obfs","obfs-password","pinSHA256","up","down","alpn")
                "anytls" -> setOf("sni","hpkp")
                "vless" -> setOf("type","packetEncoding","security","fp","sni","flow","encryption","alpn","pbk","sid")
                else -> return null
            }
            if (params.keys.any { it !in allowed }) return null
            when (uri.scheme) {
                "hysteria2" -> {
                    val obfs = params["obfs"]
                    if (obfs != null && obfs != "salamander" ||
                        (obfs == "salamander") != params.containsKey("obfs-password")) return null
                    Protocol.Hy2
                }
                "anytls" -> Protocol.AnyTls
                "vless" -> {
                    if (!uuid.matches(uri.userInfo) || params["type"] != "tcp" ||
                        params["packetEncoding"] != "xudp" || params["fp"].isNullOrBlank() ||
                        (params["flow"] != null && params["flow"] != "xtls-rprx-vision") ||
                        (params["encryption"] != null && params["encryption"] != "none")) return null
                    when (params["security"]) {
                        "tls" -> if ("pbk" in params || "sid" in params) return null
                        "reality" -> if (params["pbk"].isNullOrBlank() || "sid" !in params) return null
                        else -> return null
                    }
                    Protocol.Vless
                }
                else -> null
            }
        }.getOrNull()
    }

    /** Meow's current strict import gate cannot faithfully accept VLESS xudp.
     * HY2/AnyTLS advanced options still require exact native round-trip and
     * real Meow validation, not a promise inferred from the QR scheme. */
    fun supports(raw: String, selected: Protocol, rust: Boolean): Boolean {
        if (protocol(raw) != selected) return false
        if (!rust) return true
        if (selected == Protocol.Vless) return false
        // Match the conservative existing Rust exporter boundary. The native
        // exact re-encoding is still the authoritative equivalence check.
        val params = URI(raw).rawQuery.orEmpty().split('&')
            .filter(String::isNotEmpty)
            .associate { it.substringBefore('=') to URLDecoder.decode(it.substringAfter('='), "UTF-8") }
        if (selected == Protocol.AnyTls) return params.keys.all { it == "sni" }
        if (params.keys.any { it !in setOf("sni","up","down","alpn") }) return false
        val bandwidth = Regex("[0-9]{1,6}( [KMGT]?[Bb]ps)?")
        if (listOfNotNull(params["up"],params["down"]).any { !bandwidth.matches(it) }) return false
        return params["alpn"] == null || params["alpn"] == "h3"
    }

    fun bytes(raw: String, selected: Protocol, rust: Boolean): ByteArray? {
        if (!supports(raw, selected, rust)) return null
        return (raw + "\n").toByteArray(Charsets.UTF_8)
    }
}
