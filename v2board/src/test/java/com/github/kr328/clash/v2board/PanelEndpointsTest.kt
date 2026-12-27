package com.github.kr328.clash.v2board

import org.junit.Assert.*
import org.junit.Test

class PanelEndpointsTest {
    private val frontend = "https://jc.lxseek.com"
    private val backend = "https://cdn.lxseek.link"

    @Test fun reviewedFrontendUsesExactBackendWhileOtherPanelsStaySameOrigin() {
        assertEquals(backend, PanelEndpoints.apiFor(frontend))
        assertEquals("https://panel.example", PanelEndpoints.apiFor("https://panel.example"))
        assertNull(PanelEndpoints.apiFor("http://jc.lxseek.com"))
        assertNull(PanelEndpoints.apiFor("$frontend/api/v1"))
        assertEquals("https://jc.lxseek.com:8443", PanelEndpoints.apiFor("https://jc.lxseek.com:8443"))
        assertFalse(PanelEndpoints.isBound(frontend, frontend))
        assertFalse(PanelEndpoints.isBound(frontend, "https://cdn.lxseek.link:8443"))
        assertFalse(PanelEndpoints.isBound("https://panel.example", backend))
        assertTrue(PanelEndpoints.isBound(frontend, backend))
    }

    @Test fun futureFrontendAndBackendCanBeConfiguredWithoutHardcodedChanges() {
        val raw = "https://new.example=https://api.new.example,https://backup.example=https://api.backup.example"
        val mapping = requireNotNull(PanelEndpoints.parseBindings(raw))
        assertEquals("https://api.new.example", PanelEndpoints.resolveApi("https://new.example", mapping))
        assertEquals("https://api.backup.example", PanelEndpoints.resolveApi("https://backup.example", mapping))
        assertEquals("https://same.example", PanelEndpoints.resolveApi("https://same.example", mapping))
        val changed = requireNotNull(PanelEndpoints.parseBindings("https://new.example=https://other.example"))
        assertEquals("https://other.example", PanelEndpoints.resolveApi("https://new.example", changed))
        for (bad in listOf("https://new.example=http://api.new.example", "https://new.example=https://api.new.example/path",
            "https://new.example=https://user@api.new.example", "$frontend=$backend,$frontend=https://other.example",
            "not-a-pair")) {
            assertNull(bad, PanelEndpoints.parseBindings(bad))
            assertNull(PanelEndpoints.resolveApi(frontend, PanelEndpoints.parseBindings(bad)))
        }
    }

    @Test fun subscriptionNameUsesOnlyAnUnambiguousReviewedApiBinding() {
        assertEquals("jc.lxseek.com", PanelEndpoints.subscriptionPanelHost(
            "$backend/assets/font/config.json?token=fixture"))
        assertEquals("jc.lxseek.com", PanelEndpoints.subscriptionPanelHost(
            "HTTPS://CDN.LXSEEK.LINK:443/path?token=fixture"))
        val single = mapOf("https://panel.example" to "https://api.example")
        assertEquals("panel.example", PanelEndpoints.subscriptionPanelHost("https://api.example/sub", single))
        assertNull(PanelEndpoints.subscriptionPanelHost("https://api.example/sub",
            single + ("https://another.example" to "https://api.example")))
        assertNull(PanelEndpoints.subscriptionPanelHost("https://api.example/sub", null))
        for (url in listOf("https://cdn.lxseek.link.evil.example/sub",
            "https://cdn.lxseek.link:8443/sub", "http://cdn.lxseek.link/sub",
            "https://cdn.lxseek.link@evil.example/sub", "https://user@cdn.lxseek.link/sub",
            "https://other.example/sub?origin=cdn.lxseek.link")) {
            assertNull(url, PanelEndpoints.subscriptionPanelHost(url))
        }
    }

    @Test fun apiOriginCanBeUsedForRequestsButNeverForPageOrBridge() {
        assertTrue(PanelEndpoints.allowsPage(frontend, "$frontend/#/login"))
        assertTrue(PanelEndpoints.allowsResource(frontend, "$frontend/static/js/app.js"))
        assertTrue(PanelEndpoints.allowsResource(frontend, "$backend/api/v1/guest/comm/config"))
        assertTrue(PanelEndpoints.allowsResource(frontend, "$backend/api/v1/passport/auth/login"))
        assertTrue(PanelEndpoints.allowsResource(frontend, "$backend/api/v1/user/info"))
        assertFalse(PanelEndpoints.allowsPage(frontend, "$backend/api/v1/user/info"))
        for (url in listOf("$backend/", "$backend/download/app.apk", "$backend/static/script.js",
            "$backend/api/v10/user/info", "$backend/api/v1/../download", "$backend/api/v1/%2e%2e/download",
            "https://cdn.lxseek.link.evil.example/api/v1/user/info", "https://cdn.lxseek.link:8443/api/v1/user/info",
            "http://cdn.lxseek.link/api/v1/user/info", "https://cdn.lxseek.link@evil.example/api/v1/user/info",
            "https://go.lxkjzh.top/api/v1/user/info")) {
            assertFalse(url, PanelEndpoints.allowsResource(frontend, url))
        }
    }

    @Test fun legacyCredentialDoesNotSilentlyMoveToNewApiOrigin() {
        assertFalse(SessionCredentials("fixture", "", frontend).valid)
        assertTrue(SessionCredentials("fixture", "", frontend, backend).valid)
        assertTrue(SessionCredentials("fixture", "", "https://same.example").valid)
        assertFalse(SessionCredentials("fixture", "", frontend, "https://evil.example").valid)
        assertFalse(SessionCredentials().valid)
        assertFalse(SessionCredentials("fixture", "", frontend, backend).toString().contains("fixture"))
        assertNotEquals(SessionIdentity("fixture",frontend, frontend), SessionIdentity("fixture", frontend, backend))
    }
}
