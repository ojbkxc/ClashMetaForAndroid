package com.github.kr328.clash.service.route

import java.util.UUID
import org.junit.Assert.*
import org.junit.Test

/** Frozen synthetic 200043 wire fixture: exercise actual codec, not a reimplemented policy. */
class LocalPurpose200043CompatibilityTest {
    private val profile = UUID.fromString("10000000-0000-4000-8000-000000000001")
    private val otherProfile = UUID.fromString("10000000-0000-4000-8000-000000000002")
    private val revision = "20000000-0000-4000-8000-000000000001"
    private val source = "a".repeat(64)
    private val generation = "b".repeat(64)
    private val fingerprint = "c".repeat(64)
    private val historical = """{
        "profileId":"$profile", "revision":"$revision", "routes":[
            {"purpose":"ai","group":"fixture-default","source":"$source","generation":"$generation","fingerprint":"$fingerprint"},
            {"purpose":"openai","group":"fixture-child","source":"$source","generation":"$generation","fingerprint":"$fingerprint"},
            {"purpose":"website:example.com","group":"fixture-web","source":"$source","generation":"$generation","fingerprint":"$fingerprint"},
            {"purpose":"google","group":"fixture-legacy","source":"$source","generation":"$generation"}
        ]
    }""".toByteArray(Charsets.UTF_8)

    @Test fun oldExplicitBindingsAndUnverifiedLegacyBindingRemainReadable() {
        val decoded = LocalPurposePolicyCodec.decode(profile, historical)
        assertEquals(revision, decoded.revision)
        assertEquals(4, decoded.routes.size)
        assertEquals(fingerprint, decoded.routes.first().fingerprint)
        assertEquals("", decoded.routes.last().fingerprint)
        assertFalse(decoded.validFor(source))
        val same = LocalPurposePolicyCodec.decode(profile, LocalPurposePolicyCodec.encode(profile, decoded))
        assertEquals(decoded, same)
        assertThrows(IllegalArgumentException::class.java) { LocalPurposePolicyCodec.decode(otherProfile, historical) }
    }

    @Test fun restartAndResetAreProfileIsolatedAndNeverRewriteOtherRows() {
        val folder = java.nio.file.Files.createTempDirectory("purpose-compatibility").toFile()
        try {
            val firstFile = folder.resolve("$profile.json")
            val otherFile = folder.resolve("$otherProfile.json")
            firstFile.writeBytes(historical)
            val other = LocalPurposePolicy(otherProfile.toString()).edit("google", "fixture-other", source, generation, fingerprint)
            val originalOther = LocalPurposePolicyCodec.encode(otherProfile, other)
            otherFile.writeBytes(originalOther)
            fun reload() = LocalPurposePolicyCodec.decode(profile, firstFile.readBytes())
            fun save(policy: LocalPurposePolicy) = firstFile.writeBytes(LocalPurposePolicyCodec.encode(profile, policy))

            val initial = reload()
            val restored = initial.edit("openai", "", source, generation)
            save(restored)
            assertEquals(restored, reload())
            assertNotEquals(initial.revision, restored.revision)
            assertEquals(initial.routes.filterNot { it.purpose == "openai" }, reload().routes)

            val changed = reload().edit("website:example.com", "fixture-updated", source, generation, fingerprint)
            save(changed)
            assertEquals(changed, reload())
            assertEquals("fixture-updated", reload().routes.single { it.purpose == "website:example.com" }.group)
            save(reload().reset())
            assertTrue(reload().routes.isEmpty())
            assertNotEquals("0", reload().revision)
            assertArrayEquals(originalOther, otherFile.readBytes())
            assertEquals(other, LocalPurposePolicyCodec.decode(otherProfile, otherFile.readBytes()))
        } finally { folder.deleteRecursively() }
    }
}
