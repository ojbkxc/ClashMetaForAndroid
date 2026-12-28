package com.github.kr328.clash

import com.github.kr328.clash.core.util.parseNumericSocketAddress
import java.net.Inet6Address
import java.net.InetAddress
import org.junit.Assert.*
import org.junit.Test

class TunOwnerAddressTest {
    @Test
    fun numericIPv4AndIPv6RetainExactSocketEndpoints() {
        val ipv4 = InetAddress.getByAddress(byteArrayOf(192.toByte(), 0, 2, 7))
        val ipv6 = InetAddress.getByAddress(ByteArray(16).apply { this[15] = 1 })
        var calls = 0
        val first = parseNumericSocketAddress("192.0.2.7:54321") {
            calls++
            assertEquals("192.0.2.7", it)
            ipv4
        }
        val second = parseNumericSocketAddress("[::1]:443") {
            calls++
            assertEquals("::1", it)
            ipv6
        }
        assertEquals(2, calls)
        assertEquals(ipv4, first!!.address)
        assertEquals(54321, first.port)
        assertEquals(ipv6, second!!.address)
        assertEquals(443, second.port)
    }

    @Test
    fun scopedIPv6IsPassedThroughWithoutChangingItsScope() {
        val scoped = Inet6Address.getByAddress(null, ByteArray(16).apply {
            this[0] = 0xfe.toByte()
            this[1] = 0x80.toByte()
            this[15] = 1
        }, 3)
        val result = parseNumericSocketAddress("[fe80::1%3]:53") {
            assertEquals("fe80::1%3", it)
            scoped
        }
        assertEquals(3, (result!!.address as Inet6Address).scopeId)
        assertEquals(53, result.port)
    }

    @Test
    fun hostnamesAndMalformedEndpointsNeverReachTheNumericAddressApi() {
        val invalid = listOf(
            "", ":80", "192.0.2.7", "192.0.2.7:", "192.0.2.7:-1", "192.0.2.7:+1",
            "192.0.2.7:65536", "192.0.2.7:2147483648", "192.0.2.7:443/path",
            "example.invalid:80", "user@192.0.2.7:80", "192.0.2.7?query:80",
            "::1:443", "[::1:443", "[]:80", "[192.0.2.7]:443", "[::1]: "
        )
        for (address in invalid) {
            assertNull(address, parseNumericSocketAddress(address) {
                fail("Invalid endpoint reached parser: $address")
                throw AssertionError(address)
            })
        }
    }

    @Test
    fun numericParserFailureDoesNotAuthorizeSocketOwnerLookup() {
        assertNull(parseNumericSocketAddress("999.0.2.7:80") {
            throw IllegalArgumentException("not an IP address")
        })
        assertNull(parseNumericSocketAddress("[not::an::ip]:80") {
            throw IllegalArgumentException("not an IP address")
        })
    }
}
