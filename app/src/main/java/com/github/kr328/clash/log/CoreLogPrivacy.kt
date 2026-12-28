package com.github.kr328.clash.log

import com.github.kr328.clash.common.log.LogPrivacy

/** Additional best-effort masking for free-form core messages, including legacy
 * captures. Fixed NETDIAG rows contain none of these fields and remain unchanged.
 * Arbitrary third-party error text cannot be guaranteed anonymous. */
internal object CoreLogPrivacy {
    private val uuid = Regex("""(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b""")
    private val webUrl = Regex("""(?i)https?://[^\s"<>]+""")
    private val ipv4 = Regex("""\b(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?\b""")
    private val bracketedIPv6 = Regex("""(?i)\[[0-9a-f:]+(?:\.[0-9]+)*(?:%[\w.-]+)?\](?::\d{1,5})?""")
    private val bareIPv6 = Regex("""(?i)(?<![\w:])(?:[0-9a-f]{0,4}:){2,}[0-9a-f:.]{0,24}(?:%[\w.-]+)?(?![\w:])""")
    private val domainPort = Regex("""(?i)(?<![\w.-])(?:[a-z0-9_-]+\.)+[a-z0-9_-]+:\d{1,5}(?!\d)""")
    private val dialNameAndRule = Regex("""(?i)(\[(?:TCP|UDP)\]\s+dial\s+)[^\r\n]{0,1024}?\s+\(match[ \t]+[^\r\n)]{0,1024}\)""")

    fun redact(message: String): String {
        if (message.startsWith("[UNFRAMED: time unknown] [APP] NETDIAG v2 ")) {
            // Unframed data has no valid original observation time and may
            // be truncated or forged. Never turn it into a scoped receipt.
            return "[UNFRAMED: time unknown] [APP] NETDIAG v2 [unframed receipt omitted]"
        }
        if (message.startsWith("[APP] NETDIAG v2 ")) {
            return if (DiagnosticNetworkSummary.isValidNodeReceipt(message)) message
            else "[APP] NETDIAG v2 [malformed receipt omitted]"
        }
        var safe = LogPrivacy.redact(message)
        safe = dialNameAndRule.replace(safe) { it.groupValues[1] + "[ROUTE] (match [RULE])" }
        safe = webUrl.replace(safe, "[URL]")
        safe = uuid.replace(safe, "[ID]")
        // Mask bracketed IPv6 first (including optional port), before IPv4
        // embedded inside IPv6; then bare IPv6 and regular endpoint literals.
        safe = bracketedIPv6.replace(safe) { if (':' in it.value.substringBefore(']')) "[IP]" else it.value }
        safe = bareIPv6.replace(safe, "[IP]")
        safe = ipv4.replace(safe, "[IP]")
        return domainPort.replace(safe, "[HOST]")
    }
}
