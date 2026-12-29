package com.github.kr328.clash

import com.github.kr328.clash.design.model.CustomWebsiteRoute
import com.github.kr328.clash.design.model.LocalPurposeKind
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import org.junit.Assert.*
import org.junit.Test

/** Public model acceptance; all hosts, groups and identifiers are synthetic and offline. */
class CustomWebsiteAcceptanceTest {
    @Test fun canonicalWireBoundariesAndNormalization() {
        val accepted = listOf("www.example.com", "a-b.abc", "0.1a", "xn--test.example",
            "a".repeat(63) + ".example", List(3) { "a".repeat(63) }.joinToString(".") + "." + "a".repeat(61))
        assertEquals(253, accepted.last().length)
        accepted.forEach { host ->
            assertEquals("website:$host", CustomWebsiteRoute.normalizeId(host))
            assertEquals(host, CustomWebsiteRoute.host("website:$host"))
        }
        assertEquals("website:www.example.com", CustomWebsiteRoute.normalizeId("WWW.Example.COM"))
        val bad = listOf("", "example", ".example.com", "example.com.", "a..com", "a-.com", "-a.com",
            "https://example.com", "user@example.com", "example.com:443", "example.com/path",
            "example.com?token=synthetic", "example.com#fragment", "*.example.com",
            "a_b.example.com", "a b.com", "a\u0000.com", "a\n.com", "你好.example.com",
            "192.0.2.1", "2001:db8::1", "a.123", "a.local", "a.localhost", "a.internal", "a.lan",
            "a.home", "a.test", "a.invalid", "a".repeat(64) + ".example", accepted.last() + "a")
        bad.forEach { host ->
            assertNull("invalid host length ${host.length}", CustomWebsiteRoute.normalizeId(host))
            assertNull("invalid wire length ${host.length}", CustomWebsiteRoute.host("website:$host"))
        }
        listOf("WEBSITE:example.com", "website:Example.com", "website: example.com", "website:example.com ").forEach {
            assertNull(CustomWebsiteRoute.host(it))
        }
    }

    @Test fun websiteCapacityDoesNotAffectBuiltinEditOrExistingEntries() {
        val custom = (1..32).associate { "website:h$it.example.com" to "group-a" }
        val snapshot = LocalPurposeRoutes("fixture-profile", "fixture-revision", "fixture-generation",
            mapOf(LocalPurposeKind.AI to "group-a"), listOf("group-a", "group-b"),
            LocalPurposeStatus.Applied, custom)
        assertFalse(snapshot.canChange("website:another.example.com", "group-b"))
        assertTrue(snapshot.canChange("website:h1.example.com", "group-b"))
        assertTrue(snapshot.canChange("website:h1.example.com", ""))
        assertTrue(snapshot.canChange(LocalPurposeKind.OpenAI, "group-b"))
        assertFalse(snapshot.canChange("website:bad.example.com", "guess"))
        assertFalse(snapshot.canChange("website:bad.example.com", ""))
        assertFalse(snapshot.canChange("website:EXAMPLE.COM", "group-a"))
        assertFalse(snapshot.copy(customRoutes = custom + ("website:extra.example.com" to "group-a")).canEdit)
        assertEquals("group-a", snapshot.effectiveLocalGroup(LocalPurposeKind.OpenAI))
        assertEquals("", snapshot.group("website:unsaved.example.com"))
    }
}
