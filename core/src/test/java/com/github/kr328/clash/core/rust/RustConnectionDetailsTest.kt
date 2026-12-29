package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.*
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test
import java.io.Closeable
import java.net.InetAddress
import java.net.ServerSocket
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class RustConnectionDetailsTest {
    private fun id(n: Int) = UUID(0, n.toLong())
    private val scope = ConnectionScope(ConnectionEngine.RUST, id(1), id(2), 7)
    private fun row(n: Int, up: Long = 0, down: Long = 0) = buildJsonObject {
        put("id", id(n).toString())
        put("upload", up); put("download", down)
        put("rule", "DOMAIN-SUFFIX"); put("rulePayload", "fixture.test")
        putJsonArray("chains") { add("line 1"); add("Proxy") }
        putJsonObject("metadata") {
            put("type", "Inner"); put("network", "tcp")
            put("host", "h.fixture.test")
            put("dnsMode", "normal")
            put("process", "com.fixture.app"); put("uid", 10001)
            // These must not enter any returned record.
            put("processPath", "/credential/path")
            put("inboundUser", "super-secret")
        }
    }
    private fun envelope(rows: List<JsonObject>) = buildJsonObject {
        put("uploadTotal", 0L); put("downloadTotal", 0L); put("memory", 0L)
        put("connections", JsonArray(rows))
    }
    private fun patch(original: JsonObject, vararg fields: Pair<String, JsonElement>) =
        JsonObject(original.toMutableMap().apply { putAll(fields) })
    private fun assertError(code: String, f: () -> Unit) {
        try { f(); fail("expected $code") } catch (e: RustControlException) {
            assertEquals(code, e.code)
            assertFalse(e.toString().contains("super-secret"))
        }
    }
    private fun snap(result: ConnectionSnapshotResult) = (result as ConnectionSnapshotResult.Available).snapshot
    private fun parseDetails(rows: List<JsonObject>): ActiveConnectionSnapshot {
        val input = RustConnectionDetailsParser.parse(envelope(rows))
        return snap(ActiveConnectionSnapshot.create(
            ConnectionSampleToken(scope, id(13), 1), scope, RustConnectionDetailsParser.capabilities,
            input.complete, input.entries,
        ) { name, uid -> name == "com.fixture.app" && uid == 10001 })
    }
    private fun all(result: ActiveConnectionSnapshot): List<ActiveConnectionRow> {
        val rows = ArrayList<ActiveConnectionRow>()
        var cursor: ConnectionPageCursor? = null
        do {
            val page = result.page(scope, cursor) as ActiveConnectionsPage.Available
            assertTrue(page.rows.size <= 32)
            rows.addAll(page.rows)
            cursor = page.next
        } while (cursor != null)
        return rows
    }

    @Test fun exactPinnedShapeAndZeroByteActiveConnectionArePreserved() {
        val sample = parseDetails(listOf(row(25)))
        val active = all(sample).single()
        assertEquals(id(25), active.id)
        assertEquals("com.fixture.app", active.application.value)
        assertEquals("h.fixture.test", active.destination.value?.value)
        assertEquals("DOMAIN-SUFFIX", active.matchedRule.value?.type)
        assertEquals("fixture.test", active.matchedRule.value?.payload)
        assertEquals(listOf("line 1", "Proxy"), active.chain.value?.hops)
        assertEquals(ConnectionChainOrder.LEAF_FIRST, active.chain.value?.order)
        assertEquals(0L, active.counters.value?.upload)
        assertEquals(0L, active.counters.value?.download)
        assertEquals(ConnectionRateState.UNKNOWN, active.rate.state)
        assertFalse(active.toString().contains("credential"))
        assertFalse(active.toString().contains("super-secret"))
    }

    @Test fun countLimitsAnd20_500_4096AreRealRowsNotRankingAggregation() {
        for (count in listOf(20, 500, 4096)) {
            val source = List(count) { row(it + 10, 7, 9) }.reversed()
            val result = parseDetails(source)
            assertTrue(result.complete)
            val records = all(result)
            assertEquals(count, records.size)
            assertEquals(List(count) { id(it + 10) }, records.map { it.id })
            assertTrue(records.all { it.counters.value?.total == 16L })
        }
        assertError("too_many_connections") {
            RustConnectionDetailsParser.parse(envelope(List(4097) { row(it + 10) }))
        }
    }

    @Test fun emptyObservationNeverClaimsNoFlowsAndUnknownFieldsNeverInventData() {
        val empty = parseDetails(emptyList())
        assertFalse(empty.complete) // pinned upstream error fallback has same zero envelope
        assertTrue(all(empty).isEmpty())
        val minimal = buildJsonObject { put("id", id(3).toString()) }
        val active = all(parseDetails(listOf(minimal))).single()
        assertNull(active.matchedRule.value)
        assertNull(active.chain.value)
        assertNull(active.destination.value)
        assertNull(active.application.value)
        assertNull(active.counters.value)
        assertEquals(ConnectionFieldState.UNKNOWN, active.matchedRule.state)
        assertEquals(ConnectionRateState.UNKNOWN, active.rate.state)
    }

    @Test fun fakeIpAndUnknownDnsModeCannotYieldLiteralDestinations() {
        for (dnsMode in listOf("fake-ip", "unknown")) {
            val metadata = buildJsonObject {
                put("type", "Inner"); put("dnsMode", dnsMode)
                put("host", "198.18.0.1"); put("destinationIP", "198.18.0.1")
            }
            val item = patch(row(3), "metadata" to metadata)
            assertNull(all(parseDetails(listOf(item))).single().destination.value)
            val host = patch(metadata, "sniffHost" to JsonPrimitive("observed.fixture.test"))
            val named = all(parseDetails(listOf(patch(item, "metadata" to host)))).single()
            assertEquals("observed.fixture.test", named.destination.value?.value)
        }
        val literal = buildJsonObject {
            put("type", "Inner"); put("dnsMode", "normal")
            put("destinationIP", "2001:db8::1")
        }
        val seen = all(parseDetails(listOf(patch(row(3), "metadata" to literal)))).single()
        assertEquals(ConnectionDestinationKind.IPV6, seen.destination.value?.kind)
        assertEquals("2001:db8::1", seen.destination.value?.value)
    }

    @Test fun wrongOwnerUnsafeFieldsAndUnboundedChainsStayUnknown() {
        val metadata = buildJsonObject {
            put("type", "Http"); put("uid", 10001); put("process", "com.fixture.app")
            put("host", "https://user:super-secret@fixture.test")
            put("processPath", "/private")
        }
        val malformed = patch(row(3), "metadata" to metadata,
            "rule" to JsonPrimitive("PROCESSPATH"), "rulePayload" to JsonPrimitive("/super-secret"),
            "chains" to JsonArray(List(9) { JsonPrimitive("line") }))
        val r = all(parseDetails(listOf(malformed))).single()
        assertNull(r.application.value)
        assertNull(r.destination.value)
        assertEquals("PROCESSPATH", r.matchedRule.value?.type)
        assertNull(r.matchedRule.value?.payload)
        assertNull(r.chain.value)
        val badChain = patch(row(3), "chains" to JsonArray(listOf(JsonPrimitive("a"), JsonPrimitive("vless://super-secret"))))
        assertNull(all(parseDetails(listOf(badChain))).single().chain.value)
        val parsed = RustConnectionDetailsParser.parse(envelope(listOf(malformed)))
        assertFalse(parsed.toString().contains("super-secret"))
    }

    @Test fun unexpectedSchemaInvalidUuidAndBadCountersRejectWholeSample() {
        assertError("invalid_connections") { RustConnectionDetailsParser.parse(buildJsonObject { put("connections", JsonArray(emptyList())) }) }
        assertError("invalid_connections") { RustConnectionDetailsParser.parse(patch(envelope(emptyList()), "connections" to JsonPrimitive("invalid"))) }
        assertError("invalid_connection_id") { RustConnectionDetailsParser.parse(envelope(listOf(patch(row(3), "id" to JsonPrimitive("1-2-3-4-5"))))) }
        assertError("invalid_connection_id") { RustConnectionDetailsParser.parse(envelope(listOf(row(3), row(3)))) }
        val real = "123e4567-e89b-12d3-a456-426614174000"
        assertError("invalid_connection_id") {
            RustConnectionDetailsParser.parse(envelope(listOf(
                patch(row(3), "id" to JsonPrimitive(real)), patch(row(4), "id" to JsonPrimitive(real.uppercase())))))
        }
        assertError("invalid_connection_id") { RustConnectionDetailsParser.parse(envelope(listOf(row(0)))) }
        for (bad in listOf(JsonPrimitive(-1), JsonPrimitive("5"), JsonPrimitive(1.1), JsonPrimitive(true))) {
            assertError("invalid_connection_counter") {
                RustConnectionDetailsParser.parse(envelope(listOf(patch(row(3), "upload" to bad))))
            }
        }
        val unknown = all(parseDetails(listOf(patch(row(3), "upload" to JsonNull)))).single()
        assertNull(unknown.counters.value)
    }

    /** Real local HTTP socket; only fixture JSON/token, never a real user subscription. */
    private class Stub : Closeable {
        private val server = ServerSocket(0, 8, InetAddress.getByAddress(byteArrayOf(127,0,0,1)))
        @Volatile var ep: RustControllerEndpoint? = RustControllerEndpoint(server.localPort, "fixture-token")
        @Volatile var epoch = 1L
        @Volatile var live: ConnectionScope? = null
        @Volatile var response = "{}"
        @Volatile var size: Int? = null
        @Volatile var status = 200
        @Volatile var action: (() -> Unit)? = null
        @Volatile var request: String? = null
        @Volatile var auth: String? = null
        val calls = AtomicInteger()
        @Volatile var nanos = 1_000_000_000L
        val reader = RustConnectionDetailsReader({ ep }, { epoch }, { nanos })
        private val worker = thread(isDaemon = true) {
            while (!server.isClosed) {
                val conn = try { server.accept() } catch (_: java.io.IOException) { break }
                conn.use { socket ->
                    try {
                        socket.soTimeout = 1500
                        val input = socket.getInputStream().bufferedReader(Charsets.US_ASCII)
                        request = input.readLine()
                        while (true) {
                            val l = input.readLine() ?: break
                            if (l.isEmpty()) break
                            if (l.startsWith("Authorization:")) auth = l.substringAfter(':').trim()
                        }
                        calls.incrementAndGet()
                        action?.invoke()
                        val body = response.toByteArray(Charsets.UTF_8)
                        val header = "HTTP/1.0 $status Fixture\r\nContent-Length: ${size ?: body.size}\r\n\r\n"
                        socket.getOutputStream().write(header.toByteArray(Charsets.US_ASCII))
                        socket.getOutputStream().write(body)
                    } catch (_: java.io.IOException) { }
                }
            }
        }
        override fun close() { ep = null; server.close(); worker.join(2000) }
    }

    private fun Stub.read(scope: ConnectionScope, tracking: Boolean = true,
                          prior: ActiveConnectionSnapshot? = null,
                          verify: (String, Int?) -> Boolean = { name, uid -> name == "com.fixture.app" && uid == 10001 }) =
        reader.read(scope, tracking, { live }, prior, verify)

    @Test fun authenticatedLoopbackReaderObtainsActualFixtureAndUsesRealInterval() {
        Stub().use { s ->
            s.live = scope
            s.response = envelope(listOf(row(3, 100, 50))).toString()
            val before = snap(s.read(scope))
            assertEquals("GET /connections HTTP/1.0", s.request)
            assertEquals("Bearer fixture-token", s.auth)
            assertEquals(s.nanos, before.token.elapsedNanos)
            s.nanos += 1_500_000_000L
            s.response = envelope(listOf(row(3, 220, 80))).toString()
            val after = snap(s.read(scope, prior = before))
            assertNotEquals(before.token.sampleId, after.token.sampleId)
            val rate = all(after).single().rate
            assertEquals(80L, rate.uploadPerSecond)
            assertEquals(20L, rate.downloadPerSecond)
            assertEquals(2, s.calls.get())
        }
    }

    @Test fun realHttpReads20_500_4096WithinCapsWithoutAggregation() {
        Stub().use { s ->
            s.live = scope
            for (count in listOf(20, 500, 4096)) {
                s.response = envelope(List(count) { row(it + 10, 1, 2) }.reversed()).toString()
                val result = snap(s.read(scope))
                assertTrue(result.complete)
                val records = all(result)
                assertEquals(count, records.size)
                assertEquals(List(count) { id(it + 10) }, records.map { it.id })
                assertTrue(records.all { it.counters.value?.total == 3L })
            }
            assertEquals(3, s.calls.get())
        }
    }

    @Test fun unsupportedAndStaleScopeDoNotSendAnyRequest() {
        Stub().use { s ->
            s.live = scope
            assertSame(ConnectionSnapshotResult.Unsupported, s.read(scope, tracking = false))
            assertSame(ConnectionSnapshotResult.Stale, s.read(scope.copy(generation = 8)))
            assertEquals(0, s.calls.get())
        }
    }

    @Test fun actualEpochEndpointAndProfileChangesRetireResponse() {
        for (change in 0..3) Stub().use { s ->
            s.live = scope
            s.response = envelope(listOf(row(3))).toString()
            s.action = {
                when (change) {
                    0 -> s.epoch++
                    1 -> s.ep = RustControllerEndpoint(s.ep!!.port, "replacement-token")
                    2 -> s.live = scope.copy(profileId = id(20))
                    3 -> s.live = scope.copy(ownerEpoch = id(20))
                }
            }
            assertSame(ConnectionSnapshotResult.Stale, s.read(scope))
        }
        Stub().use { s ->
            s.live = scope
            s.response = envelope(listOf(row(3))).toString()
            // Scope change during actual UID verification must retire result.
            assertSame(ConnectionSnapshotResult.Stale, s.read(scope) { _, _ ->
                s.live = scope.copy(generation = 8)
                true
            })
        }
    }

    @Test fun httpMalformedOversizeAuthAndUnsupportedAreDistinctFromEmptySuccess() {
        Stub().use { s ->
            s.live = scope
            s.size = RustConnectionDetailsParser.MAX_BODY_BYTES + 1
            assertError("invalid_size") { s.read(scope) }
            s.size = null
            s.response = "{invalid"
            assertError("invalid_json") { s.read(scope) }
            s.response = envelope(listOf(patch(row(3),"upload" to JsonPrimitive(-1)))).toString()
            assertSame(ConnectionSnapshotResult.InvalidObservation, s.read(scope))
            s.response = envelope(List(4097) { row(it + 10) }).toString()
            assertSame(ConnectionSnapshotResult.LimitExceeded, s.read(scope))
            s.status = 401
            assertError("http_401") { s.read(scope) }
            s.status = 404
            assertSame(ConnectionSnapshotResult.Unsupported, s.read(scope))
            s.status = 200
            s.response = envelope(emptyList()).toString()
            val empty = snap(s.read(scope))
            assertFalse(empty.complete)
            assertTrue(all(empty).isEmpty())
        }
    }

    @Test fun cancellationDuringParsingDoesNotProducePartialSuccess() {
        val aborted = java.util.concurrent.CancellationException("cancel")
        var count = 0
        try {
            RustConnectionDetailsParser.parse(envelope(List(20) { row(it + 3) })) {
                if (++count > 5) throw aborted
            }
            fail("should cancel")
        } catch (e: java.util.concurrent.CancellationException) {
            assertSame(aborted, e)
        }
    }
}
