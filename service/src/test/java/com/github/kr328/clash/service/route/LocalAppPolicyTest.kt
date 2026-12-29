package com.github.kr328.clash.service.route

import org.junit.Assert.*
import org.junit.Test
import kotlinx.serialization.json.*
import java.util.UUID

class LocalAppPolicyTest {
    private val id = UUID.fromString("f879e72c-50be-4606-9d30-03b9a4c47a95")
    private val second = UUID.fromString("d43d280a-a759-4993-8d6c-c053574c9503")
    private fun binding(pkg: String, target: String = "node", signer: String = "a".repeat(64)) =
        LocalAppBinding(pkg, signer, target, "b".repeat(64), "c".repeat(64))

    @Test fun independentExactEditAndReset() {
        val empty = LocalAppPolicy.empty(id)
        val first = empty.edit("example.one", binding("example.one"))
        val both = first.edit("example.two", binding("example.two"))
        assertNotEquals(first.revision, both.revision)
        assertEquals(both, both.edit("example.two", binding("example.two")))
        val reconfirm = both.edit("example.two", binding("example.two"), reconfirm = true)
        assertNotEquals(both.revision, reconfirm.revision)
        assertEquals(both.routes, reconfirm.routes)
        val revised = both.edit("example.one", binding("example.one", target = "new"))
        assertEquals(binding("example.two"), revised.routes.single { it.packageName == "example.two" })
        val removed = revised.edit("example.one", null)
        assertEquals(listOf(binding("example.two")), removed.routes)
        assertTrue(removed.reset().routes.isEmpty())
        assertTrue(first.routes.isNotEmpty()) // independent immutable prior version
    }

    @Test fun codecUsesSeparateVersionEngineAndExactProfileWithoutUid() {
        val policy = LocalAppPolicy.empty(id).edit("example.one", binding("example.one"))
        val encoded = LocalAppPolicyCodec.encode(id, policy)
        val text = encoded.toString(Charsets.UTF_8)
        assertTrue(text.contains("\"version\":1"))
        assertTrue(text.contains("\"engine\":\"go\""))
        assertFalse(text.contains("\"uid\""))
        assertEquals(policy, LocalAppPolicyCodec.decode(id, encoded))
        assertTrue(runCatching { LocalAppPolicyCodec.decode(second, encoded) }.isFailure)
        assertTrue(runCatching {
            LocalAppPolicyCodec.decode(id, text.replace("\"go\"", "\"rust\"").toByteArray())
        }.isFailure)
        assertTrue(runCatching {
            LocalAppPolicyCodec.decode(id, text.replace("\"version\":1,", "").toByteArray())
        }.isFailure)
        assertTrue(runCatching {
            LocalAppPolicyCodec.decode(id, ("{\"uid\":23," + text.substring(1)).toByteArray())
        }.isFailure)
    }

    @Test fun invalidBindingsDuplicatesAndLimitsCannotPersist() {
        val base = LocalAppPolicy.empty(id)
        val routes = (0 until 128).map { binding("example.app$it") }
        val valid = base.copy(revision = UUID.randomUUID().toString(), routes = routes)
        assertEquals(valid, LocalAppPolicyCodec.decode(id, LocalAppPolicyCodec.encode(id, valid)))
        assertTrue(runCatching { valid.edit("example.extra", binding("example.extra")) }.isFailure)
        assertTrue(runCatching { valid.copy(routes = listOf(routes.first(),routes.first())).validate(id) }.isFailure)
        for (bad in listOf(binding("not,a,package"), binding("example.ok", "GLOBAL"), binding("example.ok", signer = "old"))) {
            assertTrue(runCatching { base.edit(bad.packageName, bad) }.isFailure)
        }
        assertTrue(runCatching { LocalAppPolicyCodec.decode(id, ByteArray(LocalAppPolicy.MAX_BYTES + 1)) }.isFailure)
        assertTrue(runCatching { LocalAppPolicyCodec.decode(id, byteArrayOf(-1)) }.isFailure)
    }

    @Test fun signatureOrFingerprintChangeIsExplicitRevisionAndUnrelatedRowRemains() {
        val original = LocalAppPolicy.empty(id).edit("example.one", binding("example.one"))
            .edit("example.two", binding("example.two"))
        val newIdentity = binding("example.one", signer = "d".repeat(64)).copy(fingerprint = "e".repeat(64))
        val updated = original.edit(newIdentity.packageName, newIdentity)
        assertNotEquals(original.revision,updated.revision)
        assertEquals(newIdentity,updated.routes.single { it.packageName=="example.one" })
        assertEquals(binding("example.two"),updated.routes.single { it.packageName=="example.two" })
        assertNotEquals(original, updated)
    }

    @Test fun runtimeReceiptRequiresExactRevisionIdentityTargetAndEveryRow() {
        val a = LocalAppRuntimeBinding(binding("example.one"), 12345)
        val b = LocalAppRuntimeBinding(binding("example.two"), 12346)
        val attempted = listOf(a, b)
        fun row(binding: LocalAppRuntimeBinding, status: String) = buildJsonObject {
            put("packageName", binding.binding.packageName)
            put("uid", binding.uid)
            put("group", binding.binding.group)
            put("fingerprint", binding.binding.fingerprint)
            put("status", status)
        }
        fun receipt(revision: String, vararg rows: JsonObject) = buildJsonObject {
            putJsonObject("appPolicy") {
                put("revision", revision)
                put("routes", JsonArray(rows.toList()))
            }
        }
        val expected = UUID.randomUUID().toString()
        val applied = row(a, "applied")
        val invalid = row(b, "invalid")
        assertEquals(mapOf("example.one" to "applied", "example.two" to "invalid"),
            verifyLocalAppReceipt(expected, attempted, receipt(expected, applied, invalid)))
        assertNull(verifyLocalAppReceipt(expected, attempted, receipt("old", applied, invalid)))
        assertNull(verifyLocalAppReceipt(expected, attempted, receipt(expected, applied)))
        assertNull(verifyLocalAppReceipt(expected, attempted, receipt(expected, applied, applied)))
        assertNull(verifyLocalAppReceipt(expected, attempted,
            receipt(expected, row(a.copy(uid = 999), "applied"), invalid)))
        assertNull(verifyLocalAppReceipt(expected, attempted, receipt(expected,
            row(a.copy(binding = a.binding.copy(fingerprint = "d".repeat(64))), "applied"), invalid)))
        assertNull(verifyLocalAppReceipt(expected, attempted, receipt(expected, row(a, "saved"), invalid)))
        assertEquals(emptyMap<String,String>(), verifyLocalAppReceipt(expected, emptyList(), receipt(expected)))
        assertNull(verifyLocalAppReceipt(expected, emptyList(), null))
    }
}
