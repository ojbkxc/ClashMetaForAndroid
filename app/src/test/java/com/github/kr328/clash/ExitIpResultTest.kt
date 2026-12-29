package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class ExitIpResultTest {
    @Test fun acceptsPublicV4AndV6WithObservedTime() {
        assertEquals(ExitIpResult("8.8.8.8", false, "US", 42),
            ExitIpResult.parse("8.8.8.8", "us", 42))
        assertEquals(ExitIpResult("2606:4700:4700::1111", true, "JP", 43),
            ExitIpResult.parse("2606:4700:4700::1111", "JP", 43))
    }

    @Test fun rejectsNonPublicAndMalformedAddressesWithoutDns() {
        val invalid = listOf("", null, "api.ip.sb", "8.8.8", "1.1.1.01", "01.1.1.1", "8.8.8.8 ",
            "1.2.3.256", "8.8.8.8:80", "8.8.8.8\n", "1.2.3.-1",
            "10.0.0.1", "100.64.0.1", "127.0.0.1", "169.254.0.1", "172.16.0.1",
            "192.168.0.1", "192.0.2.1", "192.88.99.1", "198.18.0.1", "198.51.100.1",
            "203.0.113.1", "224.0.0.1", "0.0.0.0", "255.255.255.255",
            "::", "::1", "::ffff:8.8.8.8", "fe80::abcd%wlan0", "fc00::1", "ff02::1",
            "2001:db8::1", "2002::1", "2001::1", "3fff::1", "2001:470:::5")
        invalid.forEach { assertNull(it, ExitIpResult.parse(it, "US", 0)) }
    }

    @Test fun optionalUnknownOrUntrustedCountryDoesNotInvalidatePublicIp() {
        for (code in listOf(null, "ZZ", "U1", "🇺🇸", "toolong", "<html>"))
            assertEquals(ExitIpResult("1.1.1.1", false, null, 9),
                ExitIpResult.parse("1.1.1.1", code, 9))
    }
}
