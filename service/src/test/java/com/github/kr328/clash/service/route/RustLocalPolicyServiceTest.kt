package com.github.kr328.clash.service.route

import com.github.kr328.clash.core.rust.RustPurposeAppBinding
import com.github.kr328.clash.core.rust.RustPurposePrepared
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.security.MessageDigest
import java.util.UUID

class RustLocalPolicyServiceTest {
    private val id = UUID.fromString("12345678-1111-2222-3333-123456789abc")
    private val source = "a".repeat(64)
    private val generation = "b".repeat(64)
    private val fp = "c".repeat(64)
    private val app = LocalAppBinding("example.app", "d".repeat(64), "leaf", source, fp)
    private val site = LocalPurposeBinding("openai", "leaf", source, generation, fp)
    private val appRuntime = RustPurposeAppBinding(app.packageName, 10001, app.group, fp)

    @Test fun engineIsolationRequiresExplicitReconfirmAndPreservesGo() {
        val original = LocalAppPolicy.empty(id).edit(app.packageName, app)
        val projected = RustLocalPolicyService.projectApps(original)
        assertEquals("rust", projected.engine)
        assertEquals(RustLocalPolicyService.STALE, projected.routes.single().fingerprint)
        assertEquals(original.revision, projected.revision)
        val revised = projected.edit(app.packageName, app)
        assertNotEquals(projected.revision, revised.revision)
        assertEquals(app, revised.routes.single())
        assertEquals(app, original.routes.single())
        val bytes = LocalAppPolicyCodec.encode(id, revised, "rust")
        assertEquals(revised, LocalAppPolicyCodec.decode(id, bytes, "rust"))
        assertTrue(runCatching { LocalAppPolicyCodec.decode(id, bytes) }.isFailure)
        assertTrue(runCatching { LocalAppPolicyCodec.encode(id, revised) }.isFailure)
        assertTrue(runCatching {
            LocalAppPolicyCodec.decode(id, LocalAppPolicyCodec.encode(id, original), "rust")
        }.isFailure)
        assertFalse(bytes.toString(Charsets.UTF_8).contains("\"uid\""))
        assertTrue(revised.reset().routes.isEmpty())
        assertTrue(original.routes.isNotEmpty())
    }

    @Test fun staleChildIsKeptForCompilerNotSilentlyDropped() {
        val rows = listOf(site.copy(purpose = "ai"), site.copy(source = "e".repeat(64)))
        val sites = RustLocalPolicyService.websites(source, rows)
        assertEquals(1, sites.domains.single { it.pattern == "*.openai.com" }.row)
        assertEquals(0, sites.domains.single { it.pattern == "*.claude.ai" }.row)
        assertEquals(0, sites.domains.single { it.pattern == "gemini.google.com" }.row)
        val raw = RustLocalPolicyService.request(id.toString(), UUID.randomUUID().toString(), generation, sites, listOf(appRuntime))
        val request = Json.parseToJsonElement(raw).jsonObject
        val websites = request.getValue("websites").jsonArray
        assertEquals(2, websites.size)
        assertEquals(fp, websites[0].jsonObject.getValue("fingerprint").jsonPrimitive.content)
        assertEquals("openai", websites[1].jsonObject.getValue("purpose").jsonPrimitive.content)
        assertEquals(RustLocalPolicyService.STALE, websites[1].jsonObject.getValue("fingerprint").jsonPrimitive.content)
        assertEquals(10001, request.getValue("apps").jsonArray.single().jsonObject.getValue("uid").jsonPrimitive.int)
        assertFalse(raw.contains(app.signingSha256))
        assertFalse(raw.contains("\"signingSha256\""))
        val go = LocalPurposePolicy(id.toString()).edit(site.purpose, site.group, source, generation, fp)
        val projected = RustLocalPolicyService.projectWebsites(go)
        assertEquals(RustLocalPolicyService.STALE, projected.routes.single().fingerprint)
        assertEquals(fp, go.routes.single().fingerprint)
    }

    @Test fun websiteSnapshotFollowsCatalogueOrderAndExactHostsWithoutChangingRowOrder() {
        val ids = listOf("streaming", "website:z.example.org", "netflix", "website:a.example.org", "openai")
        val snapshot = RustLocalPolicyService.websites(source, ids.map { site.copy(purpose = it) })
        assertEquals(ids, snapshot.rows.map { it.purpose })
        assertEquals(listOf("a.example.org", "z.example.org"), snapshot.domains.take(2).map { it.pattern })
        assertEquals(listOf(3, 1, 4, 0, 2), snapshot.domains.map { it.row }.distinct())
        assertEquals(2, snapshot.domains.single { it.pattern == "*.netflix.com" }.row)
        assertEquals(0, snapshot.domains.single { it.pattern == "*.disneyplus.com" }.row)
        assertTrue(runCatching { RustLocalPolicyService.websites(source, listOf(site, site)) }.isFailure)
        assertTrue(runCatching { RustLocalPolicyService.websites(source, listOf(site.copy(purpose = "unknown"))) }.isFailure)
    }

    @Test fun offlineNativeFixturesMatchTheServiceCatalogueAndPreparedReceipt() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val fixture = repo.resolve("platform/rust-profile-import/tests/fixtures/local_policy_go_v1.json")
        fun JsonObject.text(key: String) = getValue(key).jsonPrimitive.content
        val cases = Json.parseToJsonElement(fixture.readText()).jsonArray.associate { it.jsonObject.text("name") to it.jsonObject }
        for (name in listOf("empty", "all-92-ordered-and-32-custom", "group-mode-and-authored-case", "credential-rotation-stale")) {
            val entry = cases.getValue(name)
            val request = entry.getValue("request").jsonObject
            val rows = request.getValue("websites").jsonArray.map { it.jsonObject }.map {
                LocalPurposeBinding(it.text("purpose"), it.text("group"), source, generation, it.text("fingerprint"))
            }
            val websites = RustLocalPolicyService.websites(source, rows)
            val apps = request.getValue("apps").jsonArray.map { it.jsonObject }.map {
                RustPurposeAppBinding(it.text("packageName"), it.getValue("uid").jsonPrimitive.int,
                    it.text("target"), it.text("fingerprint"))
            }
            // The shared offline fixture stores the decoded tree. Re-encode
            // just that field for the JNI envelope without changing any rules.
            val expected = entry.getValue("expected").jsonObject
            val runtime = expected.getValue("runtime").toString()
            val digest = MessageDigest.getInstance("SHA-256").digest(runtime.toByteArray())
                .joinToString("") { "%02x".format(it.toInt() and 255) }
            val wire = JsonObject(expected - "runtime" + mapOf("yaml" to JsonPrimitive(runtime),
                "runtimeDigest" to JsonPrimitive(digest)))
            val result = RustPurposePrepared.decode(wire.toString(), request.text("profileId"),
                request.text("revision"), request.text("sourceDigest"), apps, websites)
            assertEquals(name, request.text("sourceDigest"), result.sourceDigest)
        }
    }

    @Test fun unwiredWebsiteSnapshotIsReadOnlyEvenWithSavedRowsOrNoRows() {
        for (rows in listOf(emptyList(), listOf("unsupported"), listOf("invalid"), listOf("applied"))) {
            assertEquals("unsupported", RustLocalPolicyService.websiteSnapshotStatus(null, true, false, rows, null))
            assertEquals("unsupported", RustLocalPolicyService.websiteSnapshotStatus(null, true, false, rows, "rule"))
        }
        assertEquals("unavailable", RustLocalPolicyService.websiteSnapshotStatus(null, false, false, emptyList(), null))
        assertEquals("failed", RustLocalPolicyService.websiteSnapshotStatus("failed", true, false, emptyList(), null))
        // Existing wired states are not changed by the presentation fix.
        assertEquals("follow_subscription", RustLocalPolicyService.websiteSnapshotStatus(null, true, true, emptyList(), null))
        assertEquals("invalid", RustLocalPolicyService.websiteSnapshotStatus(null, true, true, listOf("invalid"), "rule"))
        assertEquals("pending", RustLocalPolicyService.websiteSnapshotStatus(null, true, true, listOf("pending"), null))
        assertEquals("inactive", RustLocalPolicyService.websiteSnapshotStatus(null, true, true, listOf("applied"), "global"))
        assertEquals("applied", RustLocalPolicyService.websiteSnapshotStatus(null, true, true, listOf("applied"), "rule"))
    }

    @Test fun trueReadbackFlagsInvalidSiblingAndDormantGlobal() {
        val rows = listOf(site, site.copy(purpose = "google", fingerprint = "e".repeat(64)))
        val names = mapOf("leaf" to fp)
        val statuses = listOf("prepared", "needs_reselect")
        assertEquals("applied", RustLocalPolicyService.websiteStatus("rule", statuses, names, rows, 0))
        assertEquals("invalid", RustLocalPolicyService.websiteStatus("rule", statuses, names, rows, 1))
        assertEquals("inactive", RustLocalPolicyService.websiteStatus("global", statuses, names, rows, 0))
        assertEquals("pending", RustLocalPolicyService.websiteStatus("rule", emptyList(), names, rows, 0))
        assertEquals("invalid", RustLocalPolicyService.websiteStatus("rule", statuses, emptyMap(), rows, 0))
    }

    @Test fun appNeedsExactIdentityAndVerifiedLoadedBinding() {
        val names = mapOf("leaf" to fp)
        val requested = listOf(appRuntime)
        val statuses = listOf("prepared")
        assertEquals("applied", RustLocalPolicyService.appStatus("rule", statuses, names, requested, requested, requested, 0))
        assertEquals("invalid", RustLocalPolicyService.appStatus("rule", statuses, names, requested, emptyList(), requested, 0))
        assertEquals("invalid", RustLocalPolicyService.appStatus("rule", statuses, names, requested,
            listOf(appRuntime.copy(uid = 10002)), requested, 0))
        assertEquals("inactive", RustLocalPolicyService.appStatus("global", statuses, names, requested, requested, requested, 0))
        assertEquals("invalid", RustLocalPolicyService.appStatus("rule", listOf("identity_unverified"), names, requested, requested, requested, 0))
        assertEquals("pending", RustLocalPolicyService.appStatus("rule", emptyList(), names, requested, requested, requested, 0))
    }

    @Test fun rustCapacityRejectsTooManyWithoutTruncating() {
        val request = List(65) { appRuntime.copy(packageName = "example.app$it", uid = 10001 + it) }
        assertTrue(runCatching { RustLocalPolicyService.request(id.toString(), UUID.randomUUID().toString(),
            generation, RustLocalPolicyService.websites(source, emptyList()), request) }.isFailure)
        val original = LocalAppPolicy.empty(id).copy(revision = UUID.randomUUID().toString(),
            routes = List(128) { app.copy(packageName = "example.app$it") })
        assertEquals(128, RustLocalPolicyService.projectApps(original).routes.size)
        assertEquals(128, original.routes.size)
    }

    @Test fun unwiredRustPreservesSavedWebsitePolicyAndExactAdmission() {
        val empty = LocalPurposePolicy(id.toString())
        empty.requireUnwiredRustCompatible()
        val original = empty.edit(site.purpose, site.group, source, generation, fp)
        val bytes = LocalPurposePolicyCodec.encode(id, original)
        val projected = RustLocalPolicyService.projectWebsites(LocalPurposePolicyCodec.decode(id, bytes))
        // Even a stale/different-source website remains blocked, as before.
        for (policy in listOf(projected, projected.copy(routes = projected.routes.map {
            it.copy(source = "f".repeat(64))
        }))) {
            assertEquals("subscription:rust:website-routes",
                runCatching { policy.requireUnwiredRustCompatible() }.exceptionOrNull()?.message)
        }
        assertArrayEquals(bytes, LocalPurposePolicyCodec.encode(id, original))
        assertEquals(fp, original.routes.single().fingerprint)
        assertEquals(RustLocalPolicyService.STALE, projected.routes.single().fingerprint)
        projected.reset().requireUnwiredRustCompatible()
    }

    @Test fun unwiredRustRejectsCurrentSavedAppOnlyPolicyWithoutChangingGoBytes() {
        val original = LocalAppPolicy.empty(id).edit(app.packageName, app)
        val bytes = LocalAppPolicyCodec.encode(id, original)
        val projected = RustLocalPolicyService.projectApps(LocalAppPolicyCodec.decode(id, bytes))
        val failure = runCatching { projected.requireUnwiredRustCompatible(source) }.exceptionOrNull()
        assertTrue(failure is IllegalStateException)
        assertEquals("subscription:rust:app-routes", failure?.message)
        // No app UID lookup, fingerprint rewrite or implicit reset on load.
        assertArrayEquals(bytes, LocalAppPolicyCodec.encode(id, original))
        assertEquals(fp, original.routes.single().fingerprint)
        assertEquals(RustLocalPolicyService.STALE, projected.routes.single().fingerprint)
    }

    @Test fun unwiredRustOnlyProtectsPoliciesForTheExactCurrentSource() {
        val empty = LocalAppPolicy.empty(id, "rust")
        empty.requireUnwiredRustCompatible(source)
        val unrelated = empty.edit(app.packageName, app.copy(source = "f".repeat(64)))
        unrelated.requireUnwiredRustCompatible(source)
        assertEquals(1, unrelated.routes.size)
        val current = unrelated.edit(app.packageName, app)
        val restored = LocalAppPolicyCodec.decode(id, LocalAppPolicyCodec.encode(id, current, "rust"), "rust")
        assertEquals("subscription:rust:app-routes",
            runCatching { restored.requireUnwiredRustCompatible(source) }.exceptionOrNull()?.message)
        restored.reset().requireUnwiredRustCompatible(source)
        assertEquals(1, restored.routes.size)
        assertTrue(runCatching { empty.requireUnwiredRustCompatible("unknown") }.isFailure)
    }
}
