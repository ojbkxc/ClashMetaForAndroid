package com.github.kr328.clash

import com.github.kr328.clash.common.log.LogPrivacy
import com.github.kr328.clash.design.model.LogFile
import org.junit.Assert.*
import org.junit.Test

class DiagnosticLogPrivacyTest {
    @Test fun stripsHttpCredentialsButPreservesOriginAndFailureCode() {
        val message = "HTTP 403 https://alice:secret@panel.example.org:8443/api/secret?token=qwerty#private"
        val safe = LogPrivacy.redact(message)
        assertTrue(safe.contains("HTTP 403 https://panel.example.org:8443/***"))
        for (secret in listOf("alice", "secret", "qwerty", "private")) assertFalse(safe.contains(secret))
    }

    @Test fun removesProxySubscriptionUriAndAuthenticationHeaders() {
        val safe = LogPrivacy.redact("vless://my-uuid@node.example.com:443?key=test Authorization: Bearer verysecret")
        assertFalse(safe.contains("my-uuid"))
        assertFalse(safe.contains("verysecret"))
        assertTrue(safe.contains("Authorization: ***"))
    }

    @Test fun opaqueJsonAuthAndEscapedPasswordAreRedactedWithoutRetainingTail() {
        val safe = LogPrivacy.redact("""code=400 auth_data={"session":"unknown-secret","opaque":"another value"}""")
        assertEquals("code=400 auth_data=***", safe)
        val escaped = LogPrivacy.redact("""password="some\" escaped secret" result=401""")
        assertFalse(escaped.contains("escaped"))
        assertTrue(escaped.contains("result=401"))
    }

    @Test fun subscriptionAliasesAndTransportFieldsStayOutOfDiagnostics() {
        val line = "节点HY2://pa'ss@fixture.invalid:443?k=sensitive " +
            "hysteria2://second@fixture.invalid anytls://third@fixture.invalid vless://fourth@fixture.invalid " +
            """uuid=identity auth-str=login private-key=keyvalue obfs-password=passvalue result=403"""
        for (safe in listOf(LogPrivacy.redact(line), LogPrivacy.redactSecrets(line))) {
            for (field in listOf("fixture", "pa'ss", "sensitive", "second", "third", "fourth",
                    "identity", "login", "keyvalue", "passvalue")) {
                assertFalse(safe.contains(field))
            }
            assertTrue(safe.contains("result=403"))
        }
    }

    @Test fun parserRejectsUnexpectedExtensionOverflowAndPathTraversal() {
        assertNull(LogFile.parseFromFileName("clash-123xlog"))
        assertNull(LogFile.parseFromFileName("clash-123456789012345678901.log"))
        assertNull(LogFile.parseFromFileName("../clash-123.log"))
        assertEquals(123L, LogFile.parseFromFileName("clash-123.log")?.date?.time)
    }
}
