package com.github.kr328.clash

import com.github.kr328.clash.service.ProfileStorage
import com.github.kr328.clash.service.SubscriptionFailure
import com.github.kr328.clash.v2board.PanelOrigin
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test
import java.nio.file.Files
import java.util.concurrent.TimeUnit

class SubscriptionResilienceTest {
    @Test fun rustAndEmptySubscriptionErrorsAreNotAuthenticationFailures() {
        assertEquals(SubscriptionFailure.NoSubscription, SubscriptionFailure.from(Exception("subscription:empty")))
        assertEquals(SubscriptionFailure.NotSignedIn, SubscriptionFailure.from(Exception("panel:not_authenticated")))
        for (code in listOf("credentials","protocol","rules","options","format","core")) {
            val failure = SubscriptionFailure.from(Exception("subscription:rust:$code"))
            assertTrue(failure.rustCompatibility)
            assertFalse(failure.transient)
        }
        assertFalse(SubscriptionFailure.Authorization.rustCompatibility)
        assertEquals(SubscriptionFailure.Unknown, SubscriptionFailure.from(Exception("subscription:rust:secret=fixture")))
    }

    @Test fun redirectsAndPanelTrustRequireExactHttpsOrigin() {
        assertEquals("https://panel.example", PanelOrigin.of("https://PANEL.example:443/a?token=q"))
        assertEquals("https://panel.example:8443", PanelOrigin.of("https://panel.example:8443/#/login"))
        for (invalid in listOf("http://panel.example", "https://panel.example@elsewhere.net",
            "https://panel.example:/", "https://panel.example:65536/x", "javascript:alert(1)", "https://panel.example\\@attacker.test"))
            assertNull(PanelOrigin.of(invalid))
        assertNull(PanelOrigin.configuredBase("https://panel.example/api?token=test"))
    }
    @Test fun classificationsNeverEchoCredentialsOrAssumeExpiry() {
        assertEquals(SubscriptionFailure.Authorization, SubscriptionFailure.from(Exception("subscription:http:401")))
        assertEquals(SubscriptionFailure.Certificate, SubscriptionFailure.from(Exception("subscription:cert")))
        assertEquals(SubscriptionFailure.Gone, SubscriptionFailure.from(Exception("subscription:http:410")))
        assertEquals(SubscriptionFailure.Busy, SubscriptionFailure.from(Exception("subscription:http:429")))
        assertEquals(SubscriptionFailure.PanelResponse, SubscriptionFailure.from(Exception("panel:html")))
        assertEquals(SubscriptionFailure.PanelResponse, SubscriptionFailure.from(Exception("panel:invalid")))
        assertEquals(SubscriptionFailure.Unknown, SubscriptionFailure.from(Exception("https://x.test/?token=example")))
    }
    @Test fun retryBudgetRespectsConfiguredIntervalAndIntent() {
        val mins = TimeUnit.MINUTES
        assertNull(SubscriptionFailure.Offline.retryDelay(0, 1))
        assertEquals(mins.toMillis(15), SubscriptionFailure.Offline.retryDelay(mins.toMillis(60),1))
        assertEquals(mins.toMillis(30), SubscriptionFailure.Busy.retryDelay(mins.toMillis(60),2))
        assertEquals(mins.toMillis(60), SubscriptionFailure.Busy.retryDelay(mins.toMillis(60),99))
        assertEquals(mins.toMillis(60), SubscriptionFailure.Authorization.retryDelay(mins.toMillis(60),1))
        assertEquals(mins.toMillis(60), SubscriptionFailure.PanelResponse.retryDelay(mins.toMillis(60),1))
    }
    @Test fun cancelledPersistenceRestoresPreviouslyInstalledDirectory() = runBlocking {
        val root = Files.createTempDirectory("subscription-cancel").toFile()
        try {
            val old = root.resolve("installed").apply { mkdir(); resolve("config.yaml").writeText("last good") }
            val new = root.resolve("candidate").apply { mkdir(); resolve("config.yaml").writeText("new") }
            var cancelled = false
            try { ProfileStorage.replace(new, old) { throw CancellationException("user cancelled") } }
            catch (_: CancellationException) { cancelled = true }
            assertTrue(cancelled)
            assertEquals("last good", old.resolve("config.yaml").readText())
            assertEquals("new", new.resolve("config.yaml").readText())
        } finally { root.deleteRecursively() }
    }
}
