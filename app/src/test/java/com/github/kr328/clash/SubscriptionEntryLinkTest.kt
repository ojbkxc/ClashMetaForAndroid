package com.github.kr328.clash

import com.github.kr328.clash.common.util.isHttpsSubscriptionLink
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SubscriptionEntryLinkTest {
    @Test fun importAndEditAcceptProviderLinks() {
        for (link in listOf("https://sub.example/path?token=fixture", " HTTPS://example.org:8443/a ",
            "https://[2001:db8::1]:443/path", "https://xn--fiqs8s.example/path")) {
            assertTrue(link, isHttpsSubscriptionLink(link))
        }
    }

    @Test fun rejectPlaintextCredentialsAndInvalidAuthorities() {
        for (link in listOf("", "http://example.org/", "file:///config.yaml", "https:///path",
            "https://user:pass@example.org/", "https://example.org:/path", "https://example.org:0",
            "https://example.org:65536", "https://example.org:not-a-port", "https://example.org/path\nother")) {
            assertFalse(link, isHttpsSubscriptionLink(link))
        }
    }
}
