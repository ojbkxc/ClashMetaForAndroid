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
}
