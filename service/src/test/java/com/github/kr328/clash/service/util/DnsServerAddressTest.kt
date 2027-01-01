package com.github.kr328.clash.service.util

import org.junit.Assert.assertEquals
import org.junit.Test
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress

class DnsServerAddressTest {
    @Test fun samePhysicalDnsUsesEachNativeApiFormat() {
        val ipv4 = InetAddress.getByAddress(byteArrayOf(192.toByte(), 0, 2, 53)) as Inet4Address
        assertEquals("192.0.2.53:53", ipv4.asDnsServerText(false))
        assertEquals("192.0.2.53", ipv4.asDnsServerText(true))
        val address = byteArrayOf(0xfe.toByte(), 0x80.toByte(), 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1)
        val scoped = Inet6Address.getByAddress(null, address, 7)
        assertEquals("[fe80:0:0:0:0:0:0:1%7]:53", scoped.asDnsServerText(false))
        assertEquals("fe80:0:0:0:0:0:0:1%7", scoped.asDnsServerText(true))
        val unscoped = Inet6Address.getByAddress(null, address, 0)
        assertEquals("[fe80:0:0:0:0:0:0:1]:53", unscoped.asDnsServerText(false))
        assertEquals("fe80:0:0:0:0:0:0:1", unscoped.asDnsServerText(true))
    }
}
