package com.github.kr328.clash.service.route

import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class LocalPolicyJsonKeysTest {
    private val id = UUID.fromString("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa")
    private val revision = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"
    private val source = "a".repeat(64)
    private val fingerprint = "b".repeat(64)
    private val generation = "c".repeat(64)

    private fun website() = LocalPurposePolicy(id.toString(), revision, listOf(
        LocalPurposeBinding("google", "First", source, generation, fingerprint),
        LocalPurposeBinding("website:site.example.org", "Second", source, generation, fingerprint),
    ))

    private fun apps() = LocalAppPolicy(1, "rust", id.toString(), revision, listOf(
        LocalAppBinding("com.example.fixture", source, "First", source, fingerprint),
        LocalAppBinding("com.example.other", source, "Second", source, fingerprint),
    ))

    @Test fun validSavedLegacyPoliciesAndIndependentRowsSurviveRestart() {
        val web = website()
        val app = apps()
        val go = app.copy(engine = "go")
        val webBytes = LocalPurposePolicyCodec.encode(id, web)
        val appBytes = LocalAppPolicyCodec.encode(id, app, "rust")
        repeat(2) {
            assertEquals(web, LocalPurposePolicyCodec.decode(id, webBytes))
            assertEquals(app, LocalAppPolicyCodec.decode(id, appBytes, "rust"))
            assertEquals(go, LocalAppPolicyCodec.decode(id, LocalAppPolicyCodec.encode(id, go)))
        }
        // One escape-equivalent spelling of each field remains valid; only
        // duplicate decoded keys in the same object are rejected.
        val escaped = webBytes.decodeToString().replace("\"group\"", "\"gr\\u006fup\"")
        assertEquals(web, LocalPurposePolicyCodec.decode(id, (" \n" + escaped + "\t ").encodeToByteArray()))
    }

    @Test fun websiteDuplicateOrEscapedRouteFieldsCannotReplaceSavedTargetOrFingerprint() {
        val bytes = LocalPurposePolicyCodec.encode(id, website()).decodeToString()
        val variants = listOf(
            bytes.replace("\"group\":\"First\"", "\"group\":\"First\",\"group\":\"Changed\""),
            bytes.replace("\"group\":\"First\"", "\"group\":\"First\",\"gr\\u006fup\":\"Changed\""),
            bytes.replace("\"fingerprint\":\"$fingerprint\"", "\"fingerprint\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"fingerprint\":\"$fingerprint\""),
            bytes.replace("\"revision\":\"$revision\"", "\"revision\":\"0\",\"revision\":\"$revision\""),
            bytes.replace("\"routes\":[", "\"routes\":[],\"rout\\u0065s\":["),
        )
        for (variant in variants) {
            assertNotEquals(bytes, variant)
            assertThrows(IllegalArgumentException::class.java) {
                LocalPurposePolicyCodec.decode(id, variant.encodeToByteArray())
            }
        }
    }

    @Test fun appDuplicateEnginePackageAndGroupCannotAcquireAnotherPersistedBinding() {
        val raw = LocalAppPolicyCodec.encode(id, apps(), "rust").decodeToString()
        val variants = listOf(
            raw.replace("\"engine\":\"rust\"", "\"engine\":\"go\",\"engine\":\"rust\""),
            raw.replace("\"group\":\"First\"", "\"group\":\"First\",\"gr\\u006fup\":\"Changed\""),
            raw.replace("\"packageName\":\"com.example.fixture\"", "\"packageName\":\"com.example.changed\",\"packageName\":\"com.example.fixture\""),
            raw.replace("\"profileId\":\"$id\"", "\"profileId\":\"cccccccc-cccc-4ccc-8ccc-cccccccccccc\",\"profileId\":\"$id\""),
        )
        variants.forEach {
            assertNotEquals(raw, it)
            assertThrows(IllegalArgumentException::class.java) {
                LocalAppPolicyCodec.decode(id, it.encodeToByteArray(), "rust")
            }
        }
    }

    @Test fun ambiguousPersistedFileStaysByteForByteAndNeverBecomesReadableOnRestart() {
        val temp = java.nio.file.Files.createTempDirectory("local-policy-duplicate").toFile()
        try {
            val path = temp.resolve("policy.json")
            val raw = LocalPurposePolicyCodec.encode(id, website()).decodeToString()
            val broken = raw.replace("\"group\":\"First\"", "\"group\":\"First\",\"group\":\"Changed\"").encodeToByteArray()
            path.writeBytes(broken)
            repeat(2) {
                assertThrows(IllegalArgumentException::class.java) { LocalPurposePolicyCodec.decode(id, path.readBytes()) }
                assertArrayEquals(broken, path.readBytes())
            }
        } finally { temp.deleteRecursively() }
    }

    @Test fun lexicalStringAndNestedObjectBoundariesAreNotMistakenForDuplicates() {
        LocalPolicyJsonKeys.requireUnique("""{"text":"\"group\":{[]},","list":[{"group":"A"},{"group":"B"}],"number":-12.3e+2}""")
        for (raw in listOf(
            """{"outer":{"field":"A","fiel\u0064":"B"}}""",
            """{"a":true,"a":false}""",
            """{"a":"bad\q"}""",
            """{"a":bare}""",
            """{"a":"truncated}""",
            "[".repeat(18) + "0" + "]".repeat(18),
        )) assertThrows(IllegalArgumentException::class.java) { LocalPolicyJsonKeys.requireUnique(raw) }
    }
}
