package com.github.kr328.clash.service

import org.junit.Assert.assertEquals
import org.junit.Test

class RankingSiteTest {
    @Test fun subdomainsShareAWebsiteButPrivateTenantsAndIpLiteralsStayDistinct() {
        assertEquals("example.co.uk", rankingSite("img.eu.example.co.uk"))
        assertEquals("alice.github.io", rankingSite("static.alice.github.io"))
        assertEquals("bob.github.io", rankingSite("bob.github.io"))
        for (literal in listOf("192.0.2.42", "2001:db8::1", "localhost", "co.uk")) {
            assertEquals(literal, rankingSite(literal))
        }
    }
}
