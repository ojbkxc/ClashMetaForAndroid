package com.github.kr328.clash.core

import org.junit.Assert.*
import org.junit.Test

class RustDnsDiagnosticTest {
    @Test fun onlyExactFixedCodeIsTransferred() {
        assertEquals("subscription:rust:dns:enable", RustDnsDiagnostic.reason("dns_enable"))
        assertEquals("subscription:rust:dns:enhanced-mode", RustDnsDiagnostic.reason("dns_enhanced_mode"))
        assertEquals("subscription:rust:dns:fake-ip-range", RustDnsDiagnostic.reason("dns_fake_ip_range"))
        assertEquals("subscription:rust:dns:listen", RustDnsDiagnostic.reason("dns_listen"))
        assertEquals("subscription:rust:dns:ipv6", RustDnsDiagnostic.reason("dns_ipv6"))
        assertEquals("subscription:rust:dns:filter", RustDnsDiagnostic.reason("dns_filter"))
        assertEquals("subscription:rust:dns:nameserver", RustDnsDiagnostic.reason("dns_nameserver"))
        assertEquals("subscription:rust:dns:default-nameserver", RustDnsDiagnostic.reason("dns_default_nameserver"))
        assertEquals("subscription:rust:dns:proxy-server-nameserver", RustDnsDiagnostic.reason("dns_proxy_server_nameserver"))
        assertEquals("subscription:rust:dns:policy", RustDnsDiagnostic.reason("dns_policy"))
        assertEquals("subscription:rust:dns", RustDnsDiagnostic.reason("dns_options"))
        assertNull(RustDnsDiagnostic.reason("dns_options?secret=fixture"))
        assertNull(RustDnsDiagnostic.reason("Dns_options"))
    }
    @Test fun frameNeverTreatsUnknownOrMalformedReceiptAsSuccess() {
        assertNull(RustDnsDiagnostic.importFailure(byteArrayOf(0, 1), 1))
        assertEquals("subscription:rust:dns:nameserver",
            RustDnsDiagnostic.importFailure(byteArrayOf(1) + "dns_nameserver".toByteArray(), 8))
        for (frame in listOf(null, byteArrayOf(), byteArrayOf(0), byteArrayOf(0, 1, 2),
            byteArrayOf(2, 0), byteArrayOf(1), byteArrayOf(1) + "dns_options?token=fixture".toByteArray(),
            byteArrayOf(1) + "a".repeat(128).toByteArray(), byteArrayOf(1, -1))) {
            assertEquals(RustDnsDiagnostic.Format, RustDnsDiagnostic.importFailure(frame, 1))
        }
    }

    @Test fun rowReceiptRequiresBoundedNumbersAndExactEnums() {
        assertEquals("subscription:rust:node:2:anytls:invalid-parameters",
            RustDnsDiagnostic.importFailure(byteArrayOf(2, 0, 2, 2, 3), 8))
        assertEquals("subscription:rust:node:4096:unknown:unsupported-format",
            RustDnsDiagnostic.importFailure(byteArrayOf(2, 16, 0, 0, 1), 8))
        assertEquals("subscription:rust:node:255:http:invalid-endpoint",
            RustDnsDiagnostic.importFailure(byteArrayOf(2, 0, -1, 3, 2), 8))
        for (frame in listOf(
            byteArrayOf(2, 0, 0, 2, 3), byteArrayOf(2, 16, 1, 2, 3),
            byteArrayOf(2, 0, 2, 5, 3), byteArrayOf(2, 0, 2, 2, 4),
            byteArrayOf(2, 0, 2, 2, 0), byteArrayOf(2, 0, 2, 2, 3, 0)
        )) assertEquals(RustDnsDiagnostic.Format, RustDnsDiagnostic.importFailure(frame, 8))
    }
}
