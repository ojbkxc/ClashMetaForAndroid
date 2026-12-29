package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.*
import org.junit.Assert.*
import org.junit.Test
import java.io.Closeable
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URLDecoder
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class RustControlTest {
    private data class Req(val method: String, val path: String, val auth: String?, val body: String)
    private data class Resp(val status: Int = 200, val body: String = "{}", val extra: String = "", val size: Int? = null)
    private class Stub(val respond: (Req) -> Resp) : Closeable {
        val calls = CopyOnWriteArrayList<Req>()
        val server = ServerSocket(0, 32, InetAddress.getByAddress(byteArrayOf(127,0,0,1)))
        @Volatile var ep: RustControllerEndpoint? = RustControllerEndpoint(server.localPort, "test-token")
        val client = RustControlClient { ep }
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
            assertEquals("auto", g.now); assertFalse(g.routeHealthAvailable); assertTrue(s.client.queryGroup("auto", ProxySort.Default).routeHealthAvailable)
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
}
