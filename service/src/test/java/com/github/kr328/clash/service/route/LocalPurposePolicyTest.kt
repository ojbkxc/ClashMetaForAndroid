package com.github.kr328.clash.service.route

import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class LocalPurposePolicyTest {
    private val id = UUID.randomUUID()
    private val source = "a".repeat(64)
    private val generation = "b".repeat(64)
    private val updated = "c".repeat(64)
    private val fingerprint = "d".repeat(64)

    @Test fun defaultDoesNotChangeRawSubscriptionAndNewEditIsProfileBound() {
        val empty = LocalPurposePolicy(id.toString()).validate(id)
        assertTrue(empty.routes.isEmpty())
        assertTrue(empty.validFor(source))
        val selected = empty.edit("google", "Real selector", source, generation, fingerprint)
        assertNotEquals(empty.revision, selected.revision)
        assertTrue(selected.validFor(source))
        assertFalse(selected.validFor(updated))
        assertThrows(IllegalArgumentException::class.java) { selected.validate(UUID.randomUUID()) }
    }

    @Test fun sameSourceRefreshRetainsFingerprintsButSourceChangeCannotRebindSiblings() {
        val initial = LocalPurposePolicy(id.toString())
            .edit("ai", "AI group", source, generation, fingerprint)
            .edit("google", "Google group", source, generation, fingerprint)
        assertTrue(initial.validFor(source))
        val sameSource = initial.edit("google", "Google group", source, updated, fingerprint)
        assertTrue(sameSource.validFor(source)) // Native revalidates fingerprints per group.
        val oneReconfirmed = initial.edit("google", "Google group", updated, updated, fingerprint)
        assertFalse(oneReconfirmed.validFor(updated))
        assertEquals(generation, oneReconfirmed.routes.single { it.purpose == "ai" }.generation)
        val cleared = oneReconfirmed.edit("ai", "", updated, updated)
        assertTrue(cleared.validFor(updated))
        assertEquals(listOf("google"), cleared.routes.map { it.purpose })
        val reset = cleared.edit("google", "", updated, updated)
        assertTrue(reset.routes.isEmpty())
        assertNotEquals("0", reset.revision) // A reset cannot resurrect a stale CAS request.
    }

    @Test fun allPurposeIdsCanBeSavedIndependently() {
        var policy = LocalPurposePolicy(id.toString())
        for (purpose in LocalPurposePolicy.purposes)
            policy = policy.edit(purpose, "same static group", source, generation, fingerprint)
        assertEquals(92, policy.validate(id).routes.size)
        assertTrue(policy.validFor(source))
        val cleared = policy.edit("deepseek", "", source, generation)
        assertEquals(91, cleared.routes.size)
        assertTrue(cleared.routes.any { it.purpose == "ai" })
    }

    @Test fun maximumEscapedCatalogFitsBoundedPolicyFile() {
        var policy = LocalPurposePolicy(id.toString())
        for (purpose in LocalPurposePolicy.purposes)
            policy = policy.edit(purpose, "\\".repeat(256), source, generation, fingerprint)
        val encoded = kotlinx.serialization.json.Json.encodeToString(LocalPurposePolicy.serializer(), policy)
        assertTrue(encoded.toByteArray(Charsets.UTF_8).size <= LocalPurposePolicy.MAX_POLICY_BYTES)
        assertEquals(policy, kotlinx.serialization.json.Json.decodeFromString(LocalPurposePolicy.serializer(), encoded).validate(id))
    }

    @Test fun historicalUnverifiedRecordIsReadableButCannotActivate() {
        val old = LocalPurposePolicy(id.toString(), UUID.randomUUID().toString(),
            listOf(LocalPurposeBinding("google", "group", source, generation)))
        assertEquals(old, old.validate(id))
        assertFalse(old.validFor(source))
        assertTrue(old.edit("google", "", source, generation).validFor(source))
    }

    @Test fun rejectsUnrecognizedPurposeAndRuleDelimiterAndConflictingRecords() {
        val policy = LocalPurposePolicy(id.toString())
        assertThrows(IllegalArgumentException::class.java) {
            policy.edit("unknown", "group", source, generation, fingerprint)
        }
        assertThrows(IllegalArgumentException::class.java) {
            policy.edit("ai", "target,REJECT", source, generation, fingerprint)
        }
        val selected = policy.edit("ai", "group", source, generation, fingerprint)
        assertThrows(IllegalArgumentException::class.java) {
            selected.copy(routes = selected.routes + selected.routes).validate(id)
        }
    }
    @Test fun receiptGenerationBindsSourceAndConfigButHistoricalBindingsRemainReadable() {
        val receipt = LocalPurposePolicy.bindGeneration(source, generation)
        assertEquals(receipt, LocalPurposePolicy.bindGeneration(source, generation))
        assertNotEquals(receipt, LocalPurposePolicy.bindGeneration(updated, generation))
        assertNotEquals(receipt, LocalPurposePolicy.bindGeneration(source, updated))
        assertNotEquals(receipt, generation)
        val legacy = LocalPurposePolicy(id.toString())
            .edit("ai", "group", source, generation, fingerprint)
        assertTrue(legacy.validate(id).validFor(source))
        assertFalse(legacy.validFor(updated))
    }
    @Test fun explicitChildAndParentEditsRemainIndependentAndNoOpKeepsRevision() {
        val p = LocalPurposePolicy(id.toString())
            .edit("ai", "legacy", source, generation, fingerprint)
            .edit("openai", "first", source, generation, fingerprint)
            .edit("claude", "second", source, generation, fingerprint)
        assertEquals(p, p.edit("ai", "legacy", source, generation, fingerprint))
        val clear = p.edit("openai", "", source, generation)
        assertEquals(mapOf("ai" to "legacy", "claude" to "second"), clear.routes.associate { it.purpose to it.group })
        assertEquals(listOf("claude"), clear.edit("ai", "", source, generation).routes.map { it.purpose })
    }

    @Test fun customWebsiteRequiresCanonicalDomainSyntax() {
        val p = LocalPurposePolicy(id.toString())
        val valid = "website:example.example.com"
        assertEquals("example.example.com", LocalPurposePolicy.websiteHost(valid))
        val row = p.edit(valid, "group", source, generation, fingerprint)
        assertEquals(row, row.validate(id))
        assertFalse(row.validFor(updated))
        assertEquals(p.routes, row.edit(valid, "", updated, updated).routes)
        val bad = listOf("website:", "website:example", "website:Example.com", "website:https://example.com",
            "website:example.com/path", "website:example.com?token=fixture", "website:example.com:443",
            "website:*.example.com", "website:example.com.", "website:a..com", "website:-bad.com", "website:bad-.com",
            "website:127.0.0.1", "website:[::1]", "website:one.123", "website:example.local", "website:example.localhost",
            "website:example.internal", "website:example.lan", "website:example.home", "website:example.test",
            "website:example.invalid", "website:\u0000bad.com", "website:ä.com", "website:\u007f.com",
            "website:" + "a".repeat(64) + ".com")
        for (purpose in bad) {
            assertFalse(LocalPurposePolicy.acceptsPurpose(purpose))
            assertThrows(IllegalArgumentException::class.java) { p.edit(purpose, "group", source, generation, fingerprint) }
            assertThrows(IllegalArgumentException::class.java) { row.copy(routes = listOf(row.routes.single().copy(purpose = purpose))).validate(id) }
        }
        assertThrows(IllegalArgumentException::class.java) { p.edit(valid, "group", source, generation) }
    }

    @Test fun maximumCustomAndLegacyPolicyRoundTripsAndOneClearFreesSlot() {
        var p = LocalPurposePolicy(id.toString())
        val group = "\\".repeat(256)
        for (purpose in LocalPurposePolicy.purposes) p = p.edit(purpose, group, source, generation, fingerprint)
        val custom = (0 until LocalPurposePolicy.MAX_CUSTOM_WEBSITES).map { i ->
            "website:" + i.toString().padStart(2, '0') + "a".repeat(61) + "." +
                "b".repeat(63) + "." + "c".repeat(63) + "." + "d".repeat(61)
        }
        for (purpose in custom) p = p.edit(purpose, group, source, generation, fingerprint)
        assertEquals(124, p.validate(id).routes.size)
        val encoded = kotlinx.serialization.json.Json.encodeToString(LocalPurposePolicy.serializer(), p)
        assertTrue(encoded.toByteArray(Charsets.UTF_8).size <= LocalPurposePolicy.MAX_POLICY_BYTES)
        assertEquals(p, kotlinx.serialization.json.Json.decodeFromString(LocalPurposePolicy.serializer(), encoded).validate(id))
        assertThrows(IllegalArgumentException::class.java) { p.edit("website:another.com", group, source, generation, fingerprint) }
        val cleared = p.edit(custom.first(), "", updated, updated)
        assertEquals(123, cleared.routes.size)
        assertTrue(cleared.routes.any { it.purpose == "ai" })
        assertEquals(124, cleared.edit("website:another.com", group, source, generation, fingerprint).validate(id).routes.size)
        assertThrows(IllegalArgumentException::class.java) {
            p.copy(routes = p.routes + LocalPurposeBinding("website:another.com", group, source, generation, fingerprint)).validate(id)
        }
    }

    @Test fun actualPersistenceCodecFirstSaveEditRestoreAndReset() {
        val directory = java.nio.file.Files.createTempDirectory("local-policy-test").toFile()
        try {
            val file = directory.resolve("policy.json")
            fun persist(policy: LocalPurposePolicy): LocalPurposePolicy {
                file.writeBytes(LocalPurposePolicyCodec.encode(id, policy))
                return LocalPurposePolicyCodec.decode(id, file.readBytes()).also { assertEquals(policy, it) }
            }
            val blank = LocalPurposePolicy(id.toString())
            val first = persist(blank.edit("openai", "日本2", source, generation, fingerprint))
            val website = persist(first.edit("website:example.com", "Node A", source, generation, fingerprint))
            val modified = persist(website.edit("openai", "美国1", source, generation, fingerprint))
            assertEquals(mapOf("openai" to "美国1", "website:example.com" to "Node A"),
                modified.routes.associate { it.purpose to it.group })
            val restored = persist(modified.edit("openai", "", source, generation))
            assertEquals(listOf("website:example.com"), restored.routes.map { it.purpose })
            val reset = persist(restored.reset())
            assertTrue(reset.routes.isEmpty())
            assertNotEquals(restored.revision, reset.revision)
            assertNotEquals("0", reset.revision)
            assertEquals(reset, reset.reset())
            assertThrows(Exception::class.java) {
                LocalPurposePolicyCodec.decode(id, byteArrayOf(0xc3.toByte(), 0x28))
            }
            assertThrows(IllegalArgumentException::class.java) {
                LocalPurposePolicyCodec.decode(UUID.randomUUID(), file.readBytes())
            }
        } finally { directory.deleteRecursively() }
    }
}
