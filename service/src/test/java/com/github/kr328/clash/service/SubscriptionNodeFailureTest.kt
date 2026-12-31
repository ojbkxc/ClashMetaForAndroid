package com.github.kr328.clash.service

import org.junit.Assert.*
import org.junit.Test

class SubscriptionNodeFailureTest {
    @Test fun onlyBoundedNativeCodesAreDisplayed() {
        val failure = Exception("subscription:node:2:vless:missing-reality-key")
        assertEquals(SubscriptionFailure.Format, SubscriptionFailure.from(failure))
        val issue = requireNotNull(SubscriptionFailure.nodeIssue(failure))
        assertEquals(2, issue.index)
        assertEquals("VLESS", issue.protocol)
        assertEquals(R.string.subscription_node_missing_reality_key, issue.reasonId)
        assertEquals(4096, SubscriptionFailure.nodeIssue(Exception("subscription:node:4096:anytls:missing-auth"))?.index)
        for (text in listOf(
            "subscription:node:0:vless:missing-auth",
            "subscription:node:4097:vless:missing-auth",
            "subscription:node:01:vless:missing-auth",
            "subscription:node:1:fixture.invalid:missing-auth",
            "subscription:node:1:vless:fixture-credential",
            "subscription:node:1:vless:missing-auth?token=fixture",
            "subscription:node:1:vless:missing-auth\nfixture",
            "subscription:node:" + "9".repeat(512)
        )) {
            assertNull(SubscriptionFailure.nodeIssue(Exception(text)))
            assertEquals(SubscriptionFailure.Unknown, SubscriptionFailure.from(Exception(text)))
        }
    }
    @Test fun interruptedInstallHasAnExplicitStorageRecoveryMessage() {
        val error = java.io.IOException("subscription:storage:recovery")
        val recovery = SubscriptionFailure.from(error)
        assertEquals(SubscriptionFailure.StorageRecovery, recovery)
        assertEquals(R.string.subscription_issue_storage_recovery, recovery.messageId)
        assertFalse(recovery.transient)
        assertEquals(SubscriptionFailure.Storage, SubscriptionFailure.from(java.io.IOException("subscription:storage")))
    }

    @Test fun disabledRustWebsiteRoutesHaveAnActionableCompatibilityMessage() {
        val code = "subscription:rust:website-routes"
        val failure = SubscriptionFailure.from(IllegalStateException(code))
        assertEquals(SubscriptionFailure.RustWebsiteRoutes, failure)
        assertEquals(R.string.subscription_issue_rust_website_routes, failure.messageId)
        assertTrue(failure.rustCompatibility)
        assertFalse(failure.transient)
        assertEquals(SubscriptionFailure.Unknown,
            SubscriptionFailure.from(IllegalStateException("$code?token=fixture")))
    }

    @Test fun disabledRustAppRoutesHaveAnActionableCompatibilityMessage() {
        val failure = SubscriptionFailure.from(IllegalStateException("subscription:rust:app-routes"))
        assertEquals(SubscriptionFailure.RustAppRoutes, failure)
        assertEquals(R.string.subscription_issue_rust_app_routes, failure.messageId)
        assertTrue(failure.rustCompatibility)
        assertFalse(failure.transient)
    }
    @Test fun dnsCompatibilityUsesOnlyTheExactRedactedCode() {
        val code = "subscription:rust:dns"
        val failure = SubscriptionFailure.from(IllegalStateException(code))
        assertEquals(SubscriptionFailure.RustDns, failure)
        assertEquals(R.string.subscription_issue_rust_dns, failure.messageId)
        assertTrue(failure.rustCompatibility)
        assertFalse(failure.transient)
        assertEquals(SubscriptionFailure.Unknown,
            SubscriptionFailure.from(IllegalStateException("$code?fixture=redacted")))
    }

    @Test fun providerCompatibilityUsesOnlyTheExactRedactedCode() {
        val code = "subscription:rust:providers"
        val failure = SubscriptionFailure.from(IllegalStateException(code))
        assertEquals(SubscriptionFailure.RustProviders, failure)
        assertEquals(R.string.subscription_issue_rust_providers, failure.messageId)
        assertTrue(failure.rustCompatibility)
        assertFalse(failure.transient)
        assertEquals(SubscriptionFailure.Unknown,
            SubscriptionFailure.from(IllegalStateException("$code?fixture=redacted")))
        assertEquals(SubscriptionFailure.RustOptions,
            SubscriptionFailure.from(IllegalStateException("subscription:rust:options")))
    }

    @Test fun specificDnsFieldsAreCompatibilityNotNetworkFailures() {
        val cases = mapOf(
            "subscription:rust:dns:enable" to SubscriptionFailure.RustDnsEnable,
            "subscription:rust:dns:enhanced-mode" to SubscriptionFailure.RustDnsMode,
            "subscription:rust:dns:fake-ip-range" to SubscriptionFailure.RustDnsRange,
            "subscription:rust:dns:listen" to SubscriptionFailure.RustDnsListen,
            "subscription:rust:dns:ipv6" to SubscriptionFailure.RustDnsIpv6,
            "subscription:rust:dns:filter" to SubscriptionFailure.RustDnsFilter,
            "subscription:rust:dns:nameserver" to SubscriptionFailure.RustDnsNameserver,
            "subscription:rust:dns:default-nameserver" to SubscriptionFailure.RustDnsDefaultNameserver,
            "subscription:rust:dns:proxy-server-nameserver" to SubscriptionFailure.RustDnsProxyNameserver,
            "subscription:rust:dns:policy" to SubscriptionFailure.RustDnsPolicy,
        )
        for ((code, expected) in cases) {
            assertEquals(expected, SubscriptionFailure.from(IllegalStateException(code)))
            assertTrue(expected.rustCompatibility)
            assertFalse(expected.transient)
            assertEquals(code, RustVpnStartIssue.configurationReason(code))
            assertEquals(RustVpnStartIssue.Kind.Profile, RustVpnStartIssue.classify("rust", code))
            assertEquals(SubscriptionFailure.Unknown, SubscriptionFailure.from(IllegalStateException("$code?secret=fixture")))
            assertEquals(RustVpnStartIssue.RUNTIME, RustVpnStartIssue.configurationReason("$code?secret=fixture"))
        }
    }

    @Test fun rustRowReceiptUsesExistingLocalizedMessagesAndCompatibilityState() {
        val failure = Exception("subscription:rust:node:2:anytls:invalid-parameters")
        val issue = requireNotNull(SubscriptionFailure.nodeIssue(failure))
        assertEquals(2, issue.index)
        assertEquals("AnyTLS", issue.protocol)
        assertEquals(R.string.subscription_node_invalid_parameters, issue.reasonId)
        assertEquals(SubscriptionFailure.RustFormat, SubscriptionFailure.from(failure))
        assertTrue(SubscriptionFailure.from(failure).rustCompatibility)
        for (code in listOf(
            "subscription:rust:node:4097:anytls:invalid-parameters",
            "subscription:rust:node:2:vless:invalid-parameters",
            "subscription:rust:node:2:anytls:missing-auth",
            "subscription:rust:node:2:anytls:unknown-reason",
            "subscription:rust:node:2:anytls:invalid-parameters?secret=fixture"
        )) {
            assertNull(SubscriptionFailure.nodeIssue(Exception(code)))
            assertEquals(SubscriptionFailure.Unknown, SubscriptionFailure.from(Exception(code)))
        }
    }
}
