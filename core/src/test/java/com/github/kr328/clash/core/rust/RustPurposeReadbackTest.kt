package com.github.kr328.clash.core.rust

import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test
import java.io.Closeable
import java.net.InetAddress
import java.net.ServerSocket
import java.util.Collections
import kotlin.concurrent.thread

class RustPurposeReadbackTest {
    private val id = "00000000-0000-0000-0000-000000000001"
    private val revision = "00000000-0000-0000-0000-000000000002"
    private val rawDigest = "1".repeat(64)
    private val leafDigest = "2".repeat(64)
    private val groupDigest = "3".repeat(64)
    private val app = RustPurposeAppBinding("com.fixture.app", 10042, "Group", groupDigest)
    private val site = RustPurposeWebsites.Row("fixture", "Group", groupDigest)
    private val suffix = RustPurposeWebsites.Domain(0, "*.local.example")
    private val websites = RustPurposeWebsites(listOf(site), listOf(suffix))
    private val yaml = "mode: rule\nrules: ['MATCH,DIRECT']\n"

    private fun rule(type: String, payload: String, proxy: String) = buildJsonObject {
        put("type", type); put("payload", payload); put("proxy", proxy)
    }
    private fun rules() = listOf(rule("Domain", "authored.example", "DIRECT"),
        rule("DomainSuffix", "local.example", "Group"),
        rule("AND", "((Uid,10042) && (ProcessName,com.fixture.app))", "Group"),
        rule("Match", "", "DIRECT"))
    private fun body() = buildJsonObject {
        put("ok", true); put("profileId", id); put("revision", revision)
        put("sourceDigest", rawDigest); put("mode", "rule"); put("yaml", yaml)
        put("runtimeDigest", RustNodeShares.digestBytes(yaml.toByteArray(Charsets.UTF_8)))
        put("expected", JsonArray(rules()))
        putJsonObject("targets") {
            putJsonObject("Leaf") {
                put("fingerprint", leafDigest); put("type", "anytls"); putJsonArray("members") {}
            }
            putJsonObject("Group") {
                put("fingerprint", groupDigest); put("type", "select")
                putJsonArray("members") { add("Leaf") }
            }
        }
        putJsonArray("websiteStatus") { add("prepared") }
        putJsonArray("appStatus") { add("prepared") }
        putJsonArray("appliedApps") {
            addJsonObject {
                put("uid", app.uid); put("packageName", app.packageName)
                put("target", app.target); put("fingerprint", app.fingerprint)
            }
        }
    }

    private fun decode(body: JsonObject = body(), apps: List<RustPurposeAppBinding> = listOf(app),
                       sites: RustPurposeWebsites = websites) =
        RustPurposePrepared.decode(body.toString(), id, revision, rawDigest, apps, sites)
    private fun change(o: JsonObject, key: String, value: JsonElement) = JsonObject(o + (key to value))
    private fun rejects(block: () -> Unit) {
        try {
            block()
            fail("unsupported or stale preparation was accepted")
        } catch (e: IllegalStateException) {
            assertEquals("Rust 分流准备结果无法验证，原配置未修改", e.message)
        }
    }

    @Test fun decodeBindsActualDigestsAndOnlyRequestedVerifiedApps() {
        val plan = decode().plan
        assertEquals(id, plan.profileId)
        assertEquals(revision, plan.revision)
        assertEquals(rawDigest, plan.sourceDigest)
        assertEquals(listOf(app), plan.apps)
        val frame = Json.parseToJsonElement(plan.guardFrame()).jsonObject
        assertEquals(id, frame["profileId"]!!.jsonPrimitive.content)
        assertEquals(revision, frame["revision"]!!.jsonPrimitive.content)
        val binding = frame["bindings"]!!.jsonArray.single().jsonObject
        assertEquals(setOf("uid", "packageName", "target"), binding.keys)
        assertEquals(app.uid, binding["uid"]!!.jsonPrimitive.int)
        rejects { decode(change(body(), "runtimeDigest", JsonPrimitive("4".repeat(64)))) }
        rejects { decode(change(body(), "sourceDigest", JsonPrimitive("5".repeat(64)))) }
        rejects { decode(change(body(), "revision", JsonPrimitive(id))) }
        rejects { decode(body(), listOf(app.copy(uid = 10043))) }
        rejects { decode(change(body(), "expected", JsonArray(rules().let { listOf(it[2], it[0], it[1], it[3]) }))) }
        rejects { decode(change(body(), "expected", JsonArray(rules().map { if (it["type"] == JsonPrimitive("AND")) change(it, "proxy", JsonPrimitive("Leaf")) else it }))) }
        rejects { decode(body(), List(65) { app }) }
        rejects { decode(change(body(), "mode", JsonPrimitive("direct"))) }
        rejects { decode(change(body(), "appStatus", JsonArray(listOf(JsonPrimitive("needs_reselect"))))) }
    }

    @Test fun invalidPersistedSiblingIsNotManufacturedIntoAppliedBinding() {
        val stale = app.copy(packageName = "com.fixture.stale", uid = -1)
        val wire = change(body(), "appStatus", JsonArray(listOf(
            JsonPrimitive("prepared"), JsonPrimitive("identity_unverified"))))
        val plan = decode(wire, listOf(app, stale)).plan
        assertEquals(listOf(app), plan.apps)
        assertEquals(listOf("prepared", "identity_unverified"), plan.appStatus)
        assertEquals(1, Json.parseToJsonElement(plan.guardFrame()).jsonObject["bindings"]!!.jsonArray.size)
    }

    @Test fun websiteBlockMustMatchRequestedTargetPatternTypeAndPosition() {
        val exact = RustPurposeWebsites.Domain(0, "custom.example")
        val sites = RustPurposeWebsites(listOf(site), listOf(exact, suffix))
        val custom = rule("Domain", exact.pattern, "Group")
        val (authored, local, appRule, terminal) = rules()
        fun checkBlock(vararg block: JsonObject) = decode(change(body(), "expected",
            JsonArray(listOf(authored, *block, appRule, terminal))), sites = sites)
        assertEquals(5, checkBlock(custom, local).plan.rules.size)
        rejects { checkBlock(local) }
        rejects { checkBlock(local, custom) }
        rejects { checkBlock(change(custom, "type", JsonPrimitive("DomainSuffix")), local) }
        rejects { checkBlock(custom, change(local, "type", JsonPrimitive("DomainKeyword"))) }
        rejects { checkBlock(custom, change(local, "payload", JsonPrimitive("other.example"))) }
        rejects { checkBlock(custom, change(local, "proxy", JsonPrimitive("Leaf"))) }
        rejects { checkBlock(custom, local, authored) }
    }

    @Test fun websiteStatusBindsFingerprintsAndKeepsValidSiblings() {
        val stale = RustPurposeWebsites.Row("old", "Leaf", groupDigest)
        val staleDomain = RustPurposeWebsites.Domain(1, "old.example")
        val sites = RustPurposeWebsites(listOf(site, stale), listOf(suffix, staleDomain))
        fun states(first: String, second: String) = change(body(), "websiteStatus",
            JsonArray(listOf(JsonPrimitive(first), JsonPrimitive(second))))
        val plan = decode(states("prepared", "needs_reselect"), sites = sites).plan
        assertEquals(listOf("prepared", "needs_reselect"), plan.websiteStatus)
        rejects { decode(states("needs_reselect", "prepared"), sites = sites) }
        rejects { decode(states("prepared", "identity_unverified"), sites = sites) }
        rejects { decode(states("prepared", "prepared"), sites = sites) }
        rejects { decode(sites = RustPurposeWebsites(listOf(stale), listOf(suffix))) }
        rejects { decode(change(body(), "websiteStatus", JsonArray(listOf(JsonPrimitive("needs_reselect"))))) }
    }

    private fun liveRules(disabled: Boolean = false, wrongIndex: Boolean = false) = buildJsonObject {
        putJsonArray("rules") {
            rules().forEachIndexed { index, row ->
                addJsonObject {
                    row.forEach { (k, v) -> put(k, v) }
                    put("index", if (wrongIndex && index == 2) 1 else index)
                    putJsonObject("extra") { put("disabled", disabled && index == 2) }
                }
            }
        }
    }
    private fun liveProxies(provider: String = "", groupMember: String = "Leaf") = buildJsonObject {
        putJsonObject("proxies") {
            putJsonObject("Leaf") {
                put("name", "Leaf"); put("type", "AnyTLS"); put("provider-name", provider)
            }
            putJsonObject("Group") {
                put("name", "Group"); put("type", "Selector"); put("provider-name", "")
                putJsonArray("all") { add(groupMember) }
                put("now", groupMember)
            }
        }
    }

    /** Real socket/HTTP client test against synthetic local replies. No
     * credentials or live nodes are used; this is not a device/FFI test. */
    private class Controller(
        private val answer: (String) -> JsonObject,
        private val onRequest: (String) -> Unit = {},
    ) : Closeable {
        private val socket = ServerSocket(0, 16, InetAddress.getByAddress(byteArrayOf(127,0,0,1)))
        val endpoint = RustControllerEndpoint(socket.localPort, "fixture-only-secret")
        val observed = Collections.synchronizedList(mutableListOf<String>())
        @Volatile private var stopping = false
        private val worker = thread(isDaemon = true) {
            while (!stopping) {
                try {
                    socket.accept().use { client ->
                        client.soTimeout = 2_000
                        val input = client.getInputStream().bufferedReader(Charsets.US_ASCII)
                        val request = input.readLine() ?: return@use
                        val path = request.split(' ')[1]
                        val headers = generateSequence { input.readLine()?.takeIf { it.isNotEmpty() } }.toList()
                        if ("Authorization: Bearer fixture-only-secret" !in headers) {
                            client.getOutputStream().write("HTTP/1.0 401 Unauthorized\r\nContent-Length: 0\r\n\r\n".toByteArray())
                            return@use
                        }
                        observed.add(path)
                        onRequest(path)
                        val body = answer(path).toString().toByteArray(Charsets.UTF_8)
                        client.getOutputStream().apply {
                            write("HTTP/1.0 200 OK\r\nContent-Length: ${body.size}\r\n\r\n".toByteArray())
                            write(body)
                        }
                    }
                } catch (_: Exception) { if (stopping) break }
            }
        }
        override fun close() { stopping = true; socket.close(); worker.join(2_000) }
    }

    private fun verifier(
        mode: String = "rule", rules: JsonObject = liveRules(), proxies: JsonObject = liveProxies(),
    ): Controller = Controller({ path -> when (path) {
        "/configs" -> buildJsonObject { put("mode", mode) }
        "/rules" -> rules
        "/proxies" -> proxies
        else -> error("unexpected controller endpoint")
    } })

    @Test fun readsExactAuthenticatedRuleIndicesTargetsAndMode() {
        verifier().use { endpoint ->
            assertEquals("rule", RustPurposeReadback { endpoint.endpoint }.verify(endpoint.endpoint, decode().plan, "rule"))
            assertEquals(listOf("/configs", "/rules", "/proxies", "/configs"), endpoint.observed.toList())
        }
        verifier(mode = "global").use { endpoint ->
            assertEquals("global", RustPurposeReadback { endpoint.endpoint }.verify(endpoint.endpoint, decode().plan))
            mismatch { RustPurposeReadback { endpoint.endpoint }.verify(endpoint.endpoint, decode().plan, "rule") }
        }
    }
    private fun mismatch(block: () -> Unit) {
        try {
            block()
            fail("native snapshot mismatch was accepted")
        } catch (e: RustControlException) {
            assertEquals("purpose_receipt_mismatch", e.code)
        }
    }

    @Test fun rejectsDisabledRulesWrongOrderProviderAndMembership() {
        for (controller in listOf(verifier(rules = liveRules(disabled = true)),
            verifier(rules = liveRules(wrongIndex = true)), verifier(proxies = liveProxies(provider = "fixture")),
            verifier(proxies = liveProxies(groupMember = "not-our-leaf")))) {
            controller.use { mismatch {
                RustPurposeReadback { controller.endpoint }.verify(controller.endpoint, decode().plan, "rule")
            } }
        }
    }

    @Test fun rejectsRetiredEndpointDuringRealHttpRead() {
        val plan = decode().plan
        val active = java.util.concurrent.atomic.AtomicReference<RustControllerEndpoint?>()
        val endpoint = Controller({ path -> when (path) {
            "/configs" -> buildJsonObject { put("mode", "rule") }
            "/rules" -> liveRules()
            "/proxies" -> liveProxies()
            else -> error("unexpected path")
        } }, onRequest = { if (it == "/rules") active.set(null) })
        endpoint.use {
            active.set(endpoint.endpoint)
            try {
                RustPurposeReadback { active.get() }.verify(endpoint.endpoint, plan, "rule")
                fail("retired endpoint produced a receipt")
            } catch (e: RustControlException) {
                assertEquals("engine_changed", e.code)
            }
        }
    }

    @Test fun ordinaryStaticRulesAndExtendedLeafTypesPassWhileOutOfOrderOrProcessFail() {
        val ordinaryRules = listOf(
            rule("GeoSite", "cn", "DIRECT"),
            rule("GeoIP", "US", "Group"),
            rule("IPCIDR", "192.0.2.0/24", "DIRECT"),
            rule("DstPort", "443", "Group"),
            rule("DomainSuffix", "local.example", "Group"),
            rule("AND", "((Uid,10042) && (ProcessName,com.fixture.app))", "Group"),
            rule("Match", "", "DIRECT"),
        )
        val targets = buildJsonObject {
            putJsonObject("SSLeaf") { put("fingerprint", leafDigest); put("type", "ss"); putJsonArray("members") {} }
            putJsonObject("TrojanLeaf") { put("fingerprint", leafDigest); put("type", "trojan"); putJsonArray("members") {} }
            putJsonObject("VmessLeaf") { put("fingerprint", leafDigest); put("type", "vmess"); putJsonArray("members") {} }
            putJsonObject("Group") {
                put("fingerprint", groupDigest); put("type", "select")
                putJsonArray("members") { add("SSLeaf"); add("TrojanLeaf"); add("VmessLeaf") }
            }
        }
        val wire = change(change(body(), "expected", JsonArray(ordinaryRules)), "targets", targets)
        val plan = decode(wire).plan
        val controller = Controller({ path ->
            when (path) {
                "/configs" -> buildJsonObject { put("mode", "rule") }
                "/rules" -> buildJsonObject {
                    putJsonArray("rules") {
                        ordinaryRules.forEachIndexed { idx, row ->
                            addJsonObject {
                                row.forEach { (k, v) -> put(k, v) }
                                put("index", idx)
                                putJsonObject("extra") { put("disabled", false) }
                            }
                        }
                    }
                }
                "/proxies" -> buildJsonObject {
                    putJsonObject("proxies") {
                        putJsonObject("SSLeaf") { put("name", "SSLeaf"); put("type", "Shadowsocks"); put("provider-name", "") }
                        putJsonObject("TrojanLeaf") { put("name", "TrojanLeaf"); put("type", "Trojan"); put("provider-name", "") }
                        putJsonObject("VmessLeaf") { put("name", "VmessLeaf"); put("type", "Vmess"); put("provider-name", "") }
                        putJsonObject("Group") {
                            put("name", "Group"); put("type", "Selector"); put("provider-name", "")
                            putJsonArray("all") { add("SSLeaf"); add("TrojanLeaf"); add("VmessLeaf") }
                            put("now", "SSLeaf")
                        }
                    }
                }
                else -> error("unexpected path")
            }
        })
        controller.use {
            assertEquals("rule", RustPurposeReadback { controller.endpoint }.verify(controller.endpoint, plan, "rule"))
        }
        val outOfOrder = listOf(ordinaryRules[5], ordinaryRules[1], ordinaryRules[6])
        rejects { decode(change(wire, "expected", JsonArray(outOfOrder))) }
        rejects { decode(change(wire, "expected", JsonArray(listOf(rule("ProcessName", "com.fixture.app", "Group"), ordinaryRules[6])))) }
        rejects { decode(change(wire, "expected", JsonArray(listOf(rule("OR", "((Uid,10042))", "Group"), ordinaryRules[6])))) }
    }
}

