package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.*
import org.junit.Assert.*
import org.junit.Test
import kotlinx.serialization.json.*
import java.io.Closeable
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URLDecoder
import java.util.UUID
import java.util.concurrent.CancellationException
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class RustControlTest {
    private data class Req(val method: String, val path: String, val auth: String?, val body: String)
    private data class Resp(val status: Int = 200, val body: String = "{}", val extra: String = "", val size: Int? = null)
    private class Stub(
        manualBudgetMillis: Long = 180_000L,
        probeNowNanos: () -> Long = System::nanoTime,
        val respond: (Req) -> Resp,
    ) : Closeable {
        val calls = CopyOnWriteArrayList<Req>()
        val server = ServerSocket(0, 32, InetAddress.getByAddress(byteArrayOf(127,0,0,1)))
        @Volatile var ep: RustControllerEndpoint? = RustControllerEndpoint(server.localPort, "test-token")
        val client = RustControlClient(manualBudgetMillis = manualBudgetMillis, probeNowNanos = probeNowNanos) { ep }
        init {
            thread(isDaemon = true) {
                while (!server.isClosed) {
                    val conn = try { server.accept() } catch (_: java.io.IOException) { break }
                    thread(isDaemon = true) {
                        conn.use { sock ->
                            val reader = sock.getInputStream().bufferedReader()
                            val request = reader.readLine().split(' ')
                            var auth: String? = null; var length = 0
                            while (true) {
                                val l = reader.readLine()
                                if (l.isNullOrEmpty()) break
                                when (l.substringBefore(':')) {
                                    "Authorization" -> auth = l.substringAfter(':').trim()
                                    "Content-Length" -> length = l.substringAfter(':').trim().toInt()
                                }
                            }
                            val body = StringBuilder()
                            // Requests use ASCII fixture payloads.
                            repeat(length) { body.append(reader.read().toChar()) }
                            val req = Req(request[0], request[1], auth, body.toString())
                            calls.add(req)
                            val r = respond(req)
                            val bytes = r.body.toByteArray(Charsets.UTF_8)
                            val hdr = "HTTP/1.0 ${r.status} Result\r\nContent-Length: ${r.size ?: bytes.size}\r\n${r.extra}\r\n"
                            try {
                                sock.getOutputStream().write(hdr.toByteArray(Charsets.US_ASCII))
                                sock.getOutputStream().write(bytes)
                            } catch (_: java.io.IOException) {}
                        }
                    }
                }
            }
        }
        override fun close() { ep = null; server.close() }
    }
    private fun leaf(name:String) = """{"name":"$name","type":"Hysteria2","alive":true,"history":[],"delay":7,"provider-name":""}"""
    private fun base() = """{"proxies":{"GLOBAL":{"name":"GLOBAL","type":"Selector","all":["line","auto","manual"],"now":"manual"},"line":${leaf("line")},"auto":{"name":"auto","type":"URLTest","all":["line"],"now":"line","testUrl":"https://example.invalid/test"},"manual":{"name":"manual","type":"Selector","all":["line","auto"],"now":"auto"}}}"""
    private fun error(code: String, f: () -> Unit) {
        try { f(); fail("expected $code") } catch (e: RustControlException) { assertEquals(code, e.code) }
    }

    @Test fun restorationSkipsOnlyVerifiedMissingGroupOrMember() {
        Stub { r -> when (r.path) {
            "/proxies/gone" -> Resp(404)
            "/proxies" -> Resp(body=base())
            else -> kotlin.error("unexpected request")
        } }.use { s ->
            assertEquals(RustSelectorRestoreResult.Stale,s.client.restoreSelector("gone","old"))
            assertEquals(listOf("/proxies/gone","/proxies"),s.calls.map { it.path })
            assertTrue(s.calls.all { it.method == "GET" && it.auth == "Bearer test-token" })
        }
        Stub { Resp(body="""{"name":"manual","type":"Selector","all":["new","other"],"now":"new"}""") }.use {
            assertEquals(RustSelectorRestoreResult.Stale,it.client.restoreSelector("manual","old"))
            assertEquals(1,it.calls.size)
            assertEquals("GET",it.calls.single().method)
        }
    }

    @Test fun restorationDoesNotTreatAmbiguityOrUnconfirmedMutationAsStale() {
        for (body in listOf(
            """{"name":"manual","type":"Selector","all":["old","new","new"],"now":"old"}""",
            """{"name":"manual","type":"URLTest","all":["old","new"],"now":"old"}""",
            """{"name":"manual","type":"Fallback","all":["old","new"],"now":"new"}""",
            """{"name":"manual","type":"Selector","all":["old"],"now":"absent"}""",
            """{"name":"different","type":"Selector","all":["old"],"now":"old"}"""
        )) Stub { Resp(body=body) }.use {
            assertEquals(RustSelectorRestoreResult.Unverified,it.client.restoreSelector("manual","new"))
            assertEquals(1,it.calls.size)
        }
        Stub { r -> if(r.path=="/proxies") Resp(body=base()) else Resp(404) }.use {
            assertEquals(RustSelectorRestoreResult.Unverified,it.client.restoreSelector("manual","line"))
            assertTrue(it.calls.all { c -> c.method=="GET" })
        }
        Stub { Resp(401) }.use { s -> error("http_401") { s.client.restoreSelector("manual","new") }; assertEquals(1,s.calls.size) }
        val response="""{"name":"manual","type":"Selector","all":["old","new"],"now":"old"}"""
        Stub { r -> if(r.method=="PUT") Resp(404) else Resp(body=response) }.use { s -> error("http_404") { s.client.restoreSelector("manual","new") }; assertEquals(2,s.calls.size) }
        Stub { r -> if(r.method=="PUT") Resp(204,"") else Resp(body=response) }.use { s ->
            assertEquals(RustSelectorRestoreResult.Unverified,s.client.restoreSelector("manual","new"))
            assertEquals(3,s.calls.size)
        }
    }

    @Test fun restorationRequiresActualSelectorReadback() {
        var selected="old"
        Stub { r -> if(r.method=="PUT") { selected="new"; Resp(204,"") } else
            Resp(body="""{"name":"manual","type":"Selector","all":["old","new"],"now":"$selected"}""") }.use { s ->
            assertEquals(RustSelectorRestoreResult.Restored,s.client.restoreSelector("manual","new"))
            assertEquals(1,s.calls.count { it.method=="PUT" })
            assertEquals(RustSelectorRestoreResult.Restored,s.client.restoreSelector("manual","new"))
            assertEquals(1,s.calls.count { it.method=="PUT" })
        }
    }

    @Test fun snapshotsSeparateManualGroupAutomaticGroupAndUnmeasuredRtt() {
        Stub { r -> Resp(body = when (r.path) {
            "/configs" -> """{"mode":"rule"}"""
            "/proxies" -> base()
            "/providers/proxies" -> """{"providers":{}}"""
            else -> error("unexpected path")
        }) }.use { s ->
            assertEquals(listOf("manual"), s.client.queryGroupNames(true))
            assertEquals(listOf("auto","manual"), s.client.queryGroupNames(false))
            val g = s.client.queryGroup("manual", ProxySort.Default)
            assertEquals("auto", g.now); assertTrue(g.routeHealthAvailable); assertTrue(s.client.queryGroup("auto", ProxySort.Default).routeHealthAvailable)
            assertEquals(listOf("line","auto"), g.proxies.map { it.name })
            assertEquals(0xffff,g.proxies.first().delay); assertEquals(0xffff,g.proxies.first().nodeDelay)
            assertEquals(listOf("line","",""),s.client.queryProxyGroupSelections("manual",listOf("auto","line","other")))
            assertEquals("line",s.client.querySelectedHomeProxy("manual")?.name)
            assertTrue(s.calls.all { it.auth == "Bearer test-token" })
        }
    }
    @Test fun selectionIsMemberOnlyAndReadsBackExactChoice() {
        var selected = "before"
        Stub { r ->
            when (r.method) {
                "GET" -> Resp(body = """{"type":"Selector","all":["before","after"],"now":"$selected"}""")
                else -> { if (r.body == """{"name":"after"}""") selected = "after"; Resp(204,"") }
            }
        }.use { s ->
            assertFalse(s.client.patchSelector("A/B","absent")); assertTrue(s.client.patchSelector("A/B","after"))
            assertEquals(1,s.calls.count { it.method == "PUT" })
            assertTrue(s.calls.all { it.path == "/proxies/A%2FB" })
        }
        Stub { Resp(body="""{"type":"URLTest","all":["x"],"now":"x"}""") }.use { s ->
            assertFalse(s.client.patchSelector("auto","x")); assertEquals(1,s.calls.size)
        }
    }
    @Test fun successfulTransportWithoutAppliedSelectionIsNotSuccess() {
        Stub { r -> if (r.method == "PUT") Resp(204, "") else
            Resp(body = """{"name":"test","type":"Selector","all":["old","new"],"now":"old"}""")
        }.use { assertFalse(it.client.patchSelector("test", "new")) }
    }

    @Test fun acceptsOnlyActualModesAndAppliedWrites() {
        var mode = "rule"
        Stub { r -> if (r.method == "PATCH") { mode = "global"; Resp(204,"") } else Resp(body="""{"mode":"$mode"}""") }.use { s ->
            assertEquals(TunnelState.Mode.Rule,s.client.queryTunnelState().mode)
            s.client.setMode(TunnelState.Mode.Global)
            assertEquals(TunnelState.Mode.Global,s.client.queryTunnelState().mode)
            error("unsupported_mode") { s.client.setMode(TunnelState.Mode.Script) }
        }
        Stub { Resp(body="""{"mode":"something-new"}""") }.use { s -> error("unsupported_mode") { s.client.queryTunnelState() } }
    }
    @Test fun duplicateProviderMembershipFailsClosed() {
        Stub { r -> when(r.path) {
            "/proxies" -> Resp(body = base())
            else -> Resp(body="""{"providers":{"P":{"proxies":[${leaf("line")}]}}}""")
        } }.use { s -> error("ambiguous_member") { s.client.queryGroup("manual",ProxySort.Title) } }
    }
    @Test fun providerRefreshAndDates() {
        Stub { r -> when {
            r.method == "PUT" -> Resp(204,"")
            r.path.endsWith("proxies") -> Resp(body="""{"providers":{"A":{"name":"A","type":"Proxy","vehicleType":"HTTP","updatedAt":"2026-01-01T00:00:00.987654Z","proxies":[]}}}""")
            else -> Resp(body="""{"providers":{"B":{"name":"B","type":"Rule","vehicleType":"File","updatedAt":""}}}""")
        } }.use { s ->
            val providers = s.client.queryProviders()
            assertEquals(listOf("A","B"),providers.map{it.name})
            assertEquals(1767225600987L,providers.first().updatedAt); assertEquals(0L,providers.last().updatedAt)
            s.client.updateProvider(Provider.Type.Rule,"B")
            assertEquals("/providers/rules/B",s.calls.last().path)
        }
    }
    @Test fun timeoutRedirectionAndMalformedPayloadNeverExposeSecrets() {
        Stub { Resp(302,"token-must-not-leak","Location: http://example.invalid/\r\n") }.use { s ->
            error("http_302") { s.client.queryTunnelState() }; assertEquals(1,s.calls.size)
        }
        Stub { Resp(size=99_000_000) }.use { s -> error("invalid_size") { s.client.queryTunnelState() } }
        Stub { Resp(body="{not valid json token-must-not-leak") }.use { s -> error("invalid_json") { s.client.queryTunnelState() } }
        Stub { Resp(body="""{"mode":"rule"}""") }.use { s ->
            s.ep=null; error("offline") { s.client.queryTunnelState() }; assertTrue(s.calls.isEmpty())
        }
    }
    private fun speedFixture(labels: List<String>): String {
        val group = """{"name":"auto","type":"URLTest","all":[${labels.joinToString(",") { "\"$it\"" }}],"now":"${labels.first()}","testUrl":"https://example.invalid/test","expectedStatus":"204"}"""
        return """{"proxies":{"auto":$group,${labels.joinToString(",") { "\"$it\":${leaf(it)}" }}}}"""
    }

    @Test fun batchTimeLimitRetainsVerifiedRowsAndLeavesUnsentRowsUnknown() {
        val labels = (0 until 19).map { "n$it" }
        val snapshot = speedFixture(labels)
        // No wall-clock race between a short batch budget and delayed
        // responses. Exercise both the exact and sub-millisecond boundary
        // repeatedly while keeping the real HTTP timers unchanged.
        repeat(6) { attempt ->
            val clock = java.util.concurrent.atomic.AtomicLong()
            val started = java.util.concurrent.CountDownLatch(6)
            val release = java.util.concurrent.CountDownLatch(1)
            val finished = java.util.concurrent.CountDownLatch(6)
            val outcome = java.util.concurrent.atomic.AtomicReference<Throwable?>()
            Stub(probeNowNanos = clock::get) { r -> when (r.path) {
                "/proxies" -> Resp(body = snapshot)
                "/providers/proxies" -> Resp(body = """{"providers":{}}""")
                else -> if (r.path.startsWith("/proxies/n0/")) Resp(body = """{"delay":37}""")
                    else {
                        started.countDown()
                        try {
                            check(release.await(15, java.util.concurrent.TimeUnit.SECONDS))
                            Resp(body = """{"delay":999}""")
                        } finally { finished.countDown() }
                    }
            } }.use { s ->
                val worker = thread(isDaemon = true) {
                    try { s.client.healthCheck("auto") } catch (e: Exception) { outcome.set(e) }
                }
                fun assertRetained() {
                    val rows = s.client.queryGroup("auto", ProxySort.Default).proxies
                    assertEquals(37, rows.first().delay)
                    assertTrue(rows.drop(1).all { it.delay == 0xffff && !it.routeTestFailed })
                    val probes = s.calls.filter { "/delay?" in it.path }
                    assertEquals(7, probes.size)
                    assertEquals(labels.take(7).toSet(), probes.map {
                        it.path.substringAfter("/proxies/").substringBefore("/delay?")
                    }.toSet())
                }
                try {
                    // n1..n5 block their slots; the sixth blocked call n6
                    // proves n0's actual authenticated receipt was published.
                    assertTrue(started.await(5, java.util.concurrent.TimeUnit.SECONDS))
                    assertEquals(7, s.calls.count { "/delay?" in it.path })
                    val deadline = java.util.concurrent.TimeUnit.MINUTES.toNanos(3)
                    clock.set(deadline - if (attempt % 2 == 0) 0L else 500_000L)
                    worker.join(5_000L)
                    assertFalse(worker.isAlive)
                    assertEquals("batch_timeout", (outcome.get() as? RustControlException)?.code)
                    assertRetained()
                } finally { release.countDown() }
                assertTrue(finished.await(5, java.util.concurrent.TimeUnit.SECONDS))
                // These handlers return only after the partial batch retired.
                assertRetained()
            }
        }
    }

    @Test fun manualBatchAttemptsEveryAdmittedLeafAndRetainsOnlyRealMeasurements() {
        for (count in listOf(19, 500)) {
            val labels = (0 until count).map { "n$it" }
            val snapshot = speedFixture(labels)
            val outstanding = AtomicInteger()
            val peak = AtomicInteger()
            Stub { r -> when (r.path) {
                "/proxies" -> Resp(body = snapshot)
                "/providers/proxies" -> Resp(body = """{"providers":{}}""")
                else -> {
                    val concurrent = outstanding.incrementAndGet()
                    synchronized(peak) { peak.set(maxOf(peak.get(), concurrent)) }
                    try {
                        val index = r.path.substringAfter("/proxies/n").substringBefore("/delay?").toInt()
                        when {
                            count == 19 && index == 1 -> {
                                // Exercise the actual local controller timeout once;
                                // no deliberate 8s sleeps in the 500-node test.
                                Thread.sleep(8_300L)
                                Resp(body = """{"delay":999}""")
                            }
                            index % 7 == 0 -> Resp(503)
                            index % 7 == 1 -> Resp(body = """{"delay":0}""")
                            index % 7 == 2 -> Resp(body = "{malformed")
                            index % 7 == 3 -> Resp(500)
                            else -> Resp(body = """{"delay":37}""")
                        }
                    } finally { outstanding.decrementAndGet() }
                }
            } }.use { s ->
                s.client.healthCheck("auto")
                val probes = s.calls.filter { "/delay?" in it.path }
                assertEquals(count, probes.size)
                assertEquals(labels.toSet(), probes.map { it.path.substringAfter("/proxies/").substringBefore("/delay?") }.toSet())
                assertTrue(probes.all { it.auth == "Bearer test-token" && it.method == "GET" })
                assertTrue(peak.get() in 1..6)
                val rows = s.client.queryGroup("auto", ProxySort.Default).proxies
                assertEquals(labels, rows.map { it.name })
                rows.forEachIndexed { i, row ->
                    when (i % 7) {
                        0 -> { assertEquals(0xffff, row.delay); assertTrue(row.routeTestFailed) }
                        1, 2, 3 -> {
                            assertEquals(0xffff, row.delay)
                            assertFalse(row.routeTestFailed)
                            assertEquals(0L, row.routeFreshForMs)
                        }
                        else -> { assertEquals(37, row.delay); assertTrue(row.routeFreshForMs > 0) }
                    }
                }
            }
        }
    }

    @Test fun authorizationAndMissingMembershipInvalidateEntireManualBatch() {
        val labels = (0 until 19).map { "n$it" }
        val snapshot = speedFixture(labels)
        for (status in listOf(401, 403, 404)) {
            Stub { r -> when (r.path) {
                "/proxies" -> Resp(body = snapshot)
                "/providers/proxies" -> Resp(body = """{"providers":{}}""")
                else -> if (r.path.startsWith("/proxies/n7/")) Resp(status)
                    else Resp(body = """{"delay":37}""")
            } }.use { s ->
                error("http_$status") { s.client.healthCheck("auto") }
                assertTrue(s.client.queryGroup("auto", ProxySort.Default).proxies.all {
                    it.delay == 0xffff && !it.routeTestFailed
                })
            }
        }
    }

    @Test fun reportsRealMeasurementsBoundedAtSixAndLeavesAutomaticPinsAlone() {
        val labels = (0..7).map { "n$it" }
        val group = """{"name":"auto","type":"URLTest","all":[${labels.joinToString(",") { "\"$it\"" }}],"now":"n7","testUrl":"https://example.invalid/test","expectedStatus":"204"}"""
        val snapshot = """{"proxies":{"auto":$group,${labels.joinToString(",") {"\"$it\":${leaf(it)}"}}}}"""
        val outstanding = AtomicInteger(); val peak = AtomicInteger()
        Stub { r -> when (r.path) {
            "/proxies" -> Resp(body=snapshot)
            "/providers/proxies" -> Resp(body="""{"providers":{}}""")
            else -> {
                val n=outstanding.incrementAndGet()
                synchronized(peak) { peak.set(maxOf(peak.get(),n)) }
                Thread.sleep(40); outstanding.decrementAndGet()
                if (r.path.startsWith("/proxies/n0/")) Resp(504) else Resp(body="""{"delay":230}""")
            }
        } }.use { s ->
            s.client.healthCheck("auto")
            val g = s.client.queryGroup("auto",ProxySort.Default)
            assertEquals("n7",g.now); assertTrue(g.proxies.first().routeTestFailed)
            assertEquals(0xffff,g.proxies.first().delay)
            assertEquals(230,g.proxies.last().delay); assertTrue(g.proxies.last().routeFreshForMs > 0)
            assertEquals(0xffff,g.proxies.last().nodeDelay)
            assertTrue(peak.get() in 2..6)
            val probes = s.calls.filter { "/delay?" in it.path }
            assertEquals(8,probes.size)
            assertTrue(probes.all { "url=https://example.invalid/test" in URLDecoder.decode(it.path,"UTF-8") && "expected=204" in it.path })
            assertFalse(s.calls.any { it.method != "GET" || it.path.startsWith("/group/") })
            s.ep = RustControllerEndpoint(s.server.localPort, "rotated-test-token")
            assertEquals(0xffff,s.client.queryGroup("auto",ProxySort.Default).proxies.last().delay)
        }
    }

    @Test fun sameNameDoesNotCarryMeasurementsAcrossProtocolsProvidersOrGroups() {
        val snapshot = java.util.concurrent.atomic.AtomicReference(base())
        Stub { r -> when (r.path) {
            "/proxies" -> Resp(body = snapshot.get())
            "/providers/proxies" -> Resp(body = """{"providers":{}}""")
            else -> Resp(body = """{"delay":27}""")
        } }.use { s ->
            fun member() = s.client.queryGroup("auto", ProxySort.Default).proxies.single()
            s.client.healthCheck("auto")
            assertEquals(27, member().delay)
            for (replacement in listOf(
                leaf("line").replace("Hysteria2", "AnyTLS"),
                leaf("line").replace("provider-name\":\"\"", "provider-name\":\"new\""),
                """{"name":"line","type":"Hysteria2","all":[]}""",
            )) {
                snapshot.set(base().replace(leaf("line"), replacement))
                val row = member()
                assertEquals(0xffff, row.delay)
                assertEquals(0L, row.routeFreshForMs)
                assertFalse(row.routeTestFailed)
            }
            assertEquals(1, s.calls.count { "/delay?" in it.path })
        }
    }

    @Test fun networkChangeWithSameControllerRetiresReadingsAndInFlightPlans() {
        val started = java.util.concurrent.CountDownLatch(1)
        val resume = java.util.concurrent.CountDownLatch(1)
        val block = java.util.concurrent.atomic.AtomicBoolean(false)
        val outcome = java.util.concurrent.atomic.AtomicReference<Throwable?>()
        Stub { r -> when (r.path) {
            "/proxies" -> {
                if (block.compareAndSet(true, false)) {
                    started.countDown()
                    resume.await(5, java.util.concurrent.TimeUnit.SECONDS)
                }
                Resp(body = base())
            }
            "/providers/proxies" -> Resp(body = """{"providers":{}}""")
            else -> Resp(body = """{"delay":42}""")
        } }.use { s ->
            fun delay() = s.client.queryGroup("auto", ProxySort.Default).proxies.single().delay
            s.client.healthCheck("auto")
            assertEquals(42, delay())
            block.set(true)
            val worker = thread {
                try { s.client.healthCheckAll() } catch (e: Exception) { outcome.set(e) }
            }
            assertTrue(started.await(5, java.util.concurrent.TimeUnit.SECONDS))
            s.client.invalidateMeasurements()
            resume.countDown()
            worker.join(5000)
            assertFalse(worker.isAlive)
            assertEquals("engine_changed", (outcome.get() as? RustControlException)?.code)
            assertEquals(1, s.calls.count { "/delay?" in it.path })
            assertEquals(0xffff, delay())
            s.client.healthCheck("auto")
            assertEquals(42, delay())
        }
    }

    @Test fun profileSwitchDuringDelayedTestCannotPublishOldResponse() {
        val started = java.util.concurrent.CountDownLatch(1)
        val resume = java.util.concurrent.CountDownLatch(1)
        val outcome = java.util.concurrent.atomic.AtomicReference<Throwable?>()
        Stub { r -> when (r.path) {
            "/proxies" -> Resp(body = base())
            "/providers/proxies" -> Resp(body = """{"providers":{}}""")
            else -> {
                started.countDown(); resume.await(5, java.util.concurrent.TimeUnit.SECONDS)
                Resp(body = """{"delay":40}""")
            }
        } }.use { s ->
            val worker = thread { try { s.client.healthCheck("auto") } catch (e: Exception) { outcome.set(e) } }
            assertTrue(started.await(5, java.util.concurrent.TimeUnit.SECONDS))
            s.ep = RustControllerEndpoint(s.server.localPort, "new-test-token")
            s.client.invalidate()
            resume.countDown()
            worker.join(5000); assertFalse(worker.isAlive)
            assertEquals("engine_changed",(outcome.get() as? RustControlException)?.code)
            assertEquals(0xffff, s.client.queryGroup("auto",ProxySort.Default).proxies.first().delay)
        }
    }

    @Test fun interruptionDoesNotPublishStaleOrFakeMeasurements() {
        val started = java.util.concurrent.CountDownLatch(1)
        val resume = java.util.concurrent.CountDownLatch(1)
        val outcome = java.util.concurrent.atomic.AtomicReference<Throwable?>()
        Stub { r -> when (r.path) {
            "/proxies" -> Resp(body = base())
            "/providers/proxies" -> Resp(body = """{"providers":{}}""")
            else -> {
                started.countDown(); resume.await(5, java.util.concurrent.TimeUnit.SECONDS)
                Resp(body = """{"delay":40}""")
            }
        } }.use { s ->
            val worker = thread { try { s.client.healthCheck("auto") } catch (e: Exception) { outcome.set(e) } }
            assertTrue(started.await(5, java.util.concurrent.TimeUnit.SECONDS))
            error("probe_busy") { s.client.healthCheck("auto") }
            worker.interrupt(); worker.join(3000); resume.countDown()
            assertFalse(worker.isAlive)
            assertEquals("probe_interrupted",(outcome.get() as? RustControlException)?.code)
            assertEquals(0xffff,s.client.queryGroup("auto",ProxySort.Default).proxies.first().delay)
        }
    }

    private fun activeRow(
        id: String = "00000000-0000-4000-8000-000000000001",
        metadata: String = """{"host":"Example.Invalid.","process":"example.synthetic","uid":12345}""",
        counts: String = """"upload":17,"download":23""",
        chain: String = """["leaf","selector"]""",
    ) = """{"id":"$id","metadata":$metadata,$counts,"chains":$chain,"rulePayload":"never-return-raw"}"""

    private fun activeSnapshot(vararg rows: String) =
        """{"uploadTotal":999999,"downloadTotal":123456,"connections":[${rows.joinToString(",")}]}"""

    @Test fun rankingUsesAuthenticatedNodeTotalsAndDeduplicatesObservedConnections() {
        val calls = AtomicInteger()
        Stub { req ->
            when (req.path) {
                "/statistics" -> Resp(body = """{"proxies":{"leaf":{"upload":140,"download":50},"tiny":{"upload":0,"download":0}}}""")
                "/connections" -> Resp(body = if (calls.incrementAndGet() <= 2) activeSnapshot(activeRow(),
                    activeRow("00000000-0000-4000-8000-000000000002", metadata = """{"host":"cdn.example.invalid"}"""))
                    else activeSnapshot())
                else -> Resp(404)
            }
        }.use { s ->
            fun read() = s.client.trafficRanking("profile", 4, { it.removePrefix("cdn.") }) { name, uid ->
                name == "example.synthetic" && uid == 12345
            }
            val first = read()
            assertEquals(190L, first.nodes.single().bytes)
            assertEquals(80L, first.websites.single().bytes)
            assertEquals("example.invalid", first.websites.single().name)
            assertEquals(40L, first.applications.first { it.name == "example.synthetic" }.bytes)
            assertEquals(first, read())
            assertEquals(first, read())
            assertTrue(first.sessionNodes)
            assertTrue(s.calls.all { it.auth == "Bearer test-token" && it.method == "GET" })
            s.ep = RustControllerEndpoint(s.server.localPort, "test-token")
            assertTrue(read().applications.isEmpty())
        }
    }

    @Test fun malformedNodeTotalsFallBackAndInvalidConnectionsStillAllowRealNodeTotals() {
        Stub { req -> if (req.path == "/statistics") Resp(body =
            """{"proxies":{"https://private-fixture":{"upload":2,"download":1}}}""")
            else Resp(body = activeSnapshot(activeRow())) }.use { s ->
            val result = s.client.trafficRanking("p", 1, { it }) { _, _ -> false }
            assertFalse(result.sessionNodes)
            assertEquals("leaf", result.nodes.single().name)
            assertEquals(40L, result.nodes.single().bytes)
        }
        Stub { req -> if (req.path == "/statistics") Resp(body =
            """{"proxies":{"DIRECT":{"upload":12,"download":23}}}""")
            else Resp(body = activeSnapshot(activeRow(), activeRow())) }.use { s ->
            val result = s.client.trafficRanking("p", 1, { it }) { _, _ -> false }
            assertTrue(result.sessionNodes)
            assertFalse(result.complete)
            assertEquals(35L, result.nodes.single().bytes)
            assertTrue(result.applications.isEmpty())
        }
    }


    private fun historyObservation(up: Long, down: Long): String =
        """{"uploadTotal":999999,"downloadTotal":123456,"memory":0,"connections":[${activeRow(
            metadata = """{"type":"Inner","host":"cdn.example.invalid","dnsMode":"normal","process":"example.synthetic","uid":12345,"inboundUser":"private-fixture"}""",
            counts = """"upload":$up,"download":$down""")}]}"""

    @Test fun foregroundHistoryKeepsClosedFlowWithoutExtraRequestsOrSessionNodeTotals() {
        val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 101), UUID(0, 102), 4L)
        val epoch = UUID(0, 103)
        val window = RustTrafficDeltaWindow(scope, epoch, "UTC", firstSequence = 1)
        val reads = AtomicInteger()
        val empty = """{"uploadTotal":0,"downloadTotal":0,"memory":0,"connections":[]}"""
        Stub { req -> when (req.path) {
            "/statistics" -> Resp(body = """{"proxies":{"leaf":{"upload":300,"download":200}}}""")
            "/connections" -> Resp(body = when (reads.incrementAndGet()) {
                2 -> historyObservation(300, 400)
                3 -> historyObservation(304, 412)
                else -> empty
            })
            else -> Resp(404)
        } }.use { s ->
            fun read(second: Long, buffered: Boolean) {
                val capture = RustTrafficCaptureRequest(window, { scope }, { epoch }, {
                    RustTrafficCaptureRequest.CaptureClock(1_800_000_000_000L + second * 1000, second * 1_000_000_000L)
                }, { _, _ -> true }, { "example.invalid" }, { true }, {}, bufferOnly = buffered)
                val rank = s.client.trafficRanking(scope.profileId.toString(), 4L, { it }, capture) { _, _ -> true }
                assertEquals(500L, rank.nodes.single().bytes)
                if (buffered) {
                    assertNull(window.pendingBatch(scope, epoch))
                    assertTrue(window.acceptObservation(scope, epoch, 2, second * 1000))
                }
            }
            read(0, false)
            val first = window.pendingBatch(scope, epoch)!!
            assertTrue(window.confirm(first, scope, epoch, first.sequence))
            read(3, true)
            read(6, true)
            read(9, true)
            read(30, false)
            val second = window.pendingBatch(scope, epoch)!!
            assertEquals(2L, second.sequence)
            assertEquals(3, second.entries.size)
            assertTrue(second.entries.all { it.upload == 4L && it.download == 12L })
            assertEquals(5, reads.get())
            assertEquals(10, s.calls.size)
        }
    }

    @Test fun directRankingProjectionPreservesByteLimitForMultibyteNodeNames() {
        fun rows(leaf: String) = buildJsonObject {
            put("connections", JsonArray(List(4096) { index ->
                Json.parseToJsonElement(activeRow(UUID(0, index.toLong()).toString(), chain = """["$leaf"]"""))
            }))
        }
        // Conservative fast-path bound can overestimate an ASCII label.
        val safe = RustActiveTraffic.project(rows("a".repeat(160)), {}, true)
        assertEquals(4096, safe["entries"]!!.jsonArray.size)
        error("too_many_connections") { RustActiveTraffic.project(rows("测".repeat(160)), {}, true) }
    }

    @Test fun historyReusesExactlyOneExistingAuthenticatedConnectionsResponseAndKeepsNodeTotalsSeparate() {
        val reads = AtomicInteger()
        val clocks = AtomicInteger()
        val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 101), UUID(0, 102), 4L)
        val epoch = UUID(0, 103)
        val window = RustTrafficDeltaWindow(scope, epoch, "UTC", firstSequence = 1L)
        Stub { req -> when (req.path) {
            "/statistics" -> Resp(body = """{"proxies":{"leaf":{"upload":300,"download":200}}}""")
            "/connections" -> {
                val n = reads.incrementAndGet()
                Resp(body = historyObservation(100L + n * 10, 200L + n * 20))
            }
            else -> Resp(404)
        } }.use { s ->
            val capture = RustTrafficCaptureRequest(window, { scope }, { epoch }, {
                val n = clocks.incrementAndGet()
                RustTrafficCaptureRequest.CaptureClock(1_800_000_000_000L + n * 1000, n * 1_000_000_000L)
            }, { a, uid -> a == "example.synthetic" && uid == 12345 },
                { host -> "example.invalid".takeIf { host == "cdn.example.invalid" } }, { it == "leaf" }, {})
            fun read(withCapture: Boolean = true) = s.client.trafficRanking(scope.profileId.toString(), scope.generation,
                { it.removePrefix("cdn.") }, capture.takeIf { withCapture }) { name, uid ->
                name == "example.synthetic" && uid == 12345
            }
            val a = read()
            val first = window.pendingBatch(scope, epoch)!!
            assertTrue(first.entries.isEmpty())
            assertTrue(window.confirm(first, scope, epoch, first.sequence))
            val b = read()
            val second = window.pendingBatch(scope, epoch)!!
            assertEquals(a.nodes, b.nodes)
            assertEquals(500L, b.nodes.single().bytes) // native lifetime stats remain live-only
            assertEquals(3, second.entries.size)
            assertTrue(second.entries.all { it.upload == 10L && it.download == 20L })
            assertEquals(setOf("example.synthetic", "example.invalid", "leaf"), second.entries.map { it.label }.toSet())
            assertEquals(2, reads.get())
            assertEquals(2, clocks.get())
            read() // pending durable result must not be replaced by another batch
            assertSame(second, window.pendingBatch(scope, epoch))
            assertEquals(2, clocks.get())
            read(false) // old hot path never captures a clock or history receipt
            assertEquals(2, clocks.get())
            assertEquals(4, reads.get())
            assertEquals(4, s.calls.count { it.path == "/statistics" })
            assertEquals(4, s.calls.count { it.path == "/connections" })
            assertTrue(s.calls.all { it.method == "GET" && it.auth == "Bearer test-token" })
            assertTrue(window.confirm(second, scope, epoch, second.sequence))
        }
    }

    @Test fun historyStrictProjectionFailureAndScopeRetirementLeaveLiveRankAvailable() {
        val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 201), UUID(0, 202), 5L)
        val epoch = UUID(0, 203)
        val window = RustTrafficDeltaWindow(scope, epoch, "UTC", firstSequence = 1L)
        var current: ConnectionScope? = scope
        var malformed = true
        Stub { req -> when (req.path) {
            "/statistics" -> Resp(body = """{"proxies":{"leaf":{"upload":70,"download":30}}}""")
            "/connections" -> Resp(body = if (malformed) activeSnapshot(activeRow()) // missing required memory in strict history parser
                else historyObservation(123, 456))
            else -> Resp(404)
        } }.use { s ->
            val capture = RustTrafficCaptureRequest(window, { current }, { epoch }, {
                RustTrafficCaptureRequest.CaptureClock(1_800_000_000_000L, 1_000_000L)
            }, { _, _ -> true }, { current = null; "example.invalid" }, { true }, {})
            fun read() = s.client.trafficRanking(scope.profileId.toString(), scope.generation, { it }, capture) { _, _ -> true }
            assertEquals(100L, read().nodes.single().bytes)
            assertNull(window.pendingBatch(scope, epoch))
            malformed = false
            assertEquals(100L, read().nodes.single().bytes)
            assertNull(window.pendingBatch(scope, epoch)) // final owner check discarded unpublished data
            assertNull(window.pendingBatch(current, epoch))
            assertEquals(2, s.calls.count { it.path == "/connections" })
        }
    }

    @Test fun historyCancellationAndControllerInvalidationDoNotPublishAnUnconfirmedBatch() {
        val scope = ConnectionScope(ConnectionEngine.RUST, UUID(0, 301), UUID(0, 302), 6L)
        val epoch = UUID(0, 303)
        Stub { req -> when (req.path) {
            "/statistics" -> Resp(body = """{"proxies":{"leaf":{"upload":70,"download":30}}}""")
            "/connections" -> Resp(body = historyObservation(123, 456))
            else -> Resp(404)
        } }.use { s ->
            val window = RustTrafficDeltaWindow(scope, epoch, "UTC", firstSequence = 1L)
            val stamp = { RustTrafficCaptureRequest.CaptureClock(1_800_000_000_000L, 1_000_000L) }
            val cancelled = RustTrafficCaptureRequest(window, { scope }, { epoch }, stamp,
                { _, _ -> true }, { throw CancellationException("synthetic cancellation") }, { true }, {})
            try {
                s.client.trafficRanking(scope.profileId.toString(), scope.generation, { it }, cancelled) { _, _ -> true }
                fail("expected cancellation")
            } catch (_: CancellationException) {}
            assertNull(window.pendingBatch(scope, epoch))
            val invalidated = RustTrafficCaptureRequest(window, { scope }, { epoch }, stamp,
                { _, _ -> true }, { s.client.invalidate(); "example.invalid" }, { true }, {})
            error("engine_changed") {
                s.client.trafficRanking(scope.profileId.toString(), scope.generation, { it }, invalidated) { _, _ -> true }
            }
            assertNull(window.pendingBatch(scope, epoch))
            assertEquals(2, s.calls.count { it.path == "/connections" })
        }
    }

    @Test fun activeConnectionsWireIsSanitizedAndDoesNotDoubleCountGroups() {
        val first = activeRow(metadata = """{"host":"Example.Invalid.","process":"example.synthetic","uid":12345,"inboundUser":"private-fixture","sourceIP":"192.0.2.99"}""")
        val second = activeRow("00000000-0000-4000-8000-000000000002",
            metadata = """{"host":"example.net/path?secret=private-fixture","sniffHost":"valid.example","process":"not/package","uid":-1}""", chain = """["DIRECT"]""")
        val zero = activeRow("00000000-0000-4000-8000-000000000003", counts = """"upload":0,"download":0""")
        Stub { req -> assertEquals("/connections", req.path); Resp(body = activeSnapshot(first, second, zero)) }.use { s ->
            val raw = s.client.activeTrafficSnapshot()
            assertFalse(raw.contains("private-fixture"))
            assertFalse(raw.contains("never-return-raw"))
            assertFalse(raw.contains("selector"))
            assertFalse(raw.contains("192.0.2.99"))
            assertFalse(raw.contains("uploadTotal"))
            val decoded = Json.parseToJsonElement(raw).jsonObject
            assertEquals(JsonPrimitive("active"), decoded["scope"])
            assertEquals(JsonPrimitive(true), decoded["complete"])
            val rows = decoded.getValue("entries").jsonArray
            assertEquals(2, rows.size)
            val a = rows[0].jsonObject
            assertEquals(JsonPrimitive("example.invalid"), a["host"])
            assertEquals(JsonPrimitive("example.synthetic"), a["application"])
            assertEquals(JsonPrimitive(12345), a["uid"])
            assertEquals(JsonPrimitive("leaf"), a["node"])
            assertEquals(JsonPrimitive(17), a["upload"])
            assertEquals(JsonPrimitive(23), a["download"])
            val b = rows[1].jsonObject
            assertEquals(JsonPrimitive(""), b["application"])
            assertNull(b["uid"])
            assertEquals(JsonPrimitive("valid.example"), b["host"])
            assertEquals(JsonPrimitive("DIRECT"), b["node"])
            assertEquals("Bearer test-token", s.calls.single().auth)
        }
    }

    @Test fun activeConnectionsKeepsMissingFieldsUnknownAndUsesOnlyValidLiteralAddresses() {
        val a = activeRow(metadata = """{"host":"","sniffHost":"","destinationIP":"2001:db8::1","process":"example.synthetic","uid":null}""", chain = """[]""")
        val b = activeRow("00000000-0000-4000-8000-000000000002",
            metadata = """{"host":"","destinationIP":"198.18.0.1","dnsMode":"fake-ip","process":"example.synthetic"}""", chain = """["https://invalid.example/token"]""")
        val c = activeRow("00000000-0000-4000-8000-000000000003",
            metadata = """{"host":"user@domain.example","destinationIP":"1::2::3"}""", chain = """[]""")
        val response = RustActiveTraffic.parse(Json.parseToJsonElement(activeSnapshot(a,b,c)).jsonObject)
        val rows = Json.parseToJsonElement(response).jsonObject.getValue("entries").jsonArray.map { it.jsonObject }
        assertEquals(JsonPrimitive("2001:db8::1"), rows[0]["host"])
        rows.forEach { assertEquals(JsonPrimitive(""),it["application"]); assertEquals(JsonPrimitive(""),it["node"]) }
        assertEquals(JsonPrimitive(""), rows[1]["host"])
        assertEquals(JsonPrimitive(""), rows[2]["host"])
    }

    @Test fun activeConnectionsRejectsAmbiguousOrOversizedInputWithoutPartialTotals() {
        val duplicate = activeRow()
        error("invalid_connection_id") { RustActiveTraffic.parse(Json.parseToJsonElement(activeSnapshot(duplicate, duplicate)).jsonObject) }
        for (counts in listOf(""""upload":-1,"download":1""", """"upload":"1","download":0""", """"upload":9223372036854775808,"download":0""")) {
            error("invalid_connection_counter") { RustActiveTraffic.parse(Json.parseToJsonElement(activeSnapshot(activeRow(counts = counts))).jsonObject) }
        }
        val excessive = buildJsonObject { put("connections", JsonArray(List(4097) { JsonNull })) }
        error("too_many_connections") { RustActiveTraffic.parse(excessive) }
        Stub { Resp(size = 9 * 1024 * 1024) }.use { s -> error("invalid_size") { s.client.activeTrafficSnapshot() } }
        Stub { Resp(302,"not-a-real-secret","Location: https://example.invalid/\r\n") }.use { s ->
            error("http_302") { s.client.activeTrafficSnapshot() }
            assertEquals(1,s.calls.size)
        }
    }

    @Test fun generationAndInterruptionAbortStalledActiveSnapshot() {
        val started = java.util.concurrent.CountDownLatch(1)
        val resume = java.util.concurrent.CountDownLatch(1)
        val outcome = java.util.concurrent.atomic.AtomicReference<Throwable?>()
        Stub {
            started.countDown(); resume.await(5,java.util.concurrent.TimeUnit.SECONDS)
            Resp(body = activeSnapshot(activeRow()))
        }.use { s ->
            val worker = thread { try { s.client.activeTrafficSnapshot() } catch (e: Exception) { outcome.set(e) } }
            try {
                assertTrue(started.await(5,java.util.concurrent.TimeUnit.SECONDS))
                s.client.invalidate()
                worker.join(1200)
                assertFalse(worker.isAlive)
                assertEquals("engine_changed",(outcome.get() as? RustControlException)?.code)
            } finally { resume.countDown() }
        }
        val waiting = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        outcome.set(null)
        Stub {
            waiting.countDown(); release.await(5,java.util.concurrent.TimeUnit.SECONDS)
            Resp(body = activeSnapshot(activeRow()))
        }.use { s ->
            val worker = thread { try { s.client.activeTrafficSnapshot() } catch (e: Exception) { outcome.set(e) } }
            try {
                assertTrue(waiting.await(5,java.util.concurrent.TimeUnit.SECONDS))
                worker.interrupt()
                worker.join(1200)
                assertFalse(worker.isAlive)
                assertEquals("interrupted",(outcome.get() as? RustControlException)?.code)
            } finally { release.countDown() }
        }
    }
    @Test fun manualAndGlobalSelectorsUseActualDefaultLeafProbes() {
        val names = (0..7).map { if (it == 0) "HK / 1" else "n$it" }
        val all = names.joinToString(",") { "\"$it\"" }
        val snapshot = """{"proxies":{"manual":{"name":"manual","type":"Selector","all":[$all],"now":"${names[0]}"},"GLOBAL":{"name":"GLOBAL","type":"Selector","all":[$all,"manual"],"now":"manual"},${names.joinToString(",") { "\"$it\":${leaf(it)}" }}}}"""
        val busy = AtomicInteger()
        val peak = AtomicInteger()
        Stub { r -> when (r.path) {
            "/proxies" -> Resp(body = snapshot)
            "/providers/proxies" -> Resp(body = """{"providers":{}}""")
            else -> {
                val n = busy.incrementAndGet()
                synchronized(peak) { peak.set(maxOf(peak.get(), n)) }
                Thread.sleep(25)
                busy.decrementAndGet()
                Resp(body = """{"delay":123}""")
            }
        } }.use { s ->
            assertTrue(s.client.queryGroup("manual", ProxySort.Default).routeHealthAvailable)
            assertTrue(s.client.queryGroup("manual", ProxySort.Default).proxies.all { it.delay == 0xffff })
            s.client.healthCheck("manual")
            assertTrue(s.client.queryGroup("manual", ProxySort.Default).proxies.all { it.delay == 123 && it.routeFreshForMs > 0 })
            assertTrue(s.client.queryGroup("GLOBAL", ProxySort.Default).proxies.all { it.delay == 0xffff })
            val probes = s.calls.filter { "/delay?" in it.path }
            assertEquals(8, probes.size)
            assertTrue(peak.get() in 2..6)
            assertTrue(probes.any { it.path.startsWith("/proxies/HK%20%2F%201/delay?") })
            assertTrue(probes.all { URLDecoder.decode(it.path, "UTF-8").contains("url=https://www.gstatic.com/generate_204&expected=204") && it.method == "GET" })
            assertFalse(s.calls.any { it.path.startsWith("/group/") || it.method == "PUT" })
            s.client.healthCheck("GLOBAL")
            val global = s.client.queryGroup("GLOBAL", ProxySort.Default)
            assertEquals(8, global.proxies.count { it.delay == 123 })
            assertEquals(0xffff, global.proxies.single { it.name == "manual" }.delay)
        }
    }

    @Test fun invalidExplicitManualTargetIsNeverReplacedByDefault() {
        for (meta in listOf(", \"testUrl\":\"file:///bad\"", ", \"testUrl\":42", ", \"testUrl\":null", ", \"expectedStatus\":\"bogus\"")) {
            val row = """{"name":"manual","type":"Selector","all":["line"],"now":"line"$meta}"""
            val index = """{"proxies":{"manual":$row,"line":${leaf("line")}}}"""
            Stub { r -> when (r.path) {
                "/proxies" -> Resp(body = index)
                "/providers/proxies" -> Resp(body = """{"providers":{}}""")
                else -> kotlin.error("must not probe")
            } }.use { s ->
                assertFalse(s.client.queryGroup("manual", ProxySort.Default).routeHealthAvailable)
                error("no_probe_target") { s.client.healthCheck("manual") }
                assertFalse(s.calls.any { "/delay?" in it.path })
            }
        }
    }

}
