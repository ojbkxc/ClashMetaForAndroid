package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.ProxySort
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.Json
import org.junit.Assert.*
import org.junit.Test
import java.io.Closeable
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

class RustNodeSharesTest {
    private fun proxies(now: String = "leaf", members: String = """["leaf"]""", provider: String = "",
        leafType: String = "Hysteria2"): String = """{"proxies":{"manual":{"name":"manual","type":"Selector","all":$members,"now":"$now"},"leaf":{"name":"leaf","type":"$leafType","provider-name":"$provider"}}}"""
    private class Fixture(initial: String) : Closeable {
        val root = java.nio.file.Files.createTempDirectory("synthetic-node-share").toFile()
        val imported = File(root, "profile").apply { mkdir() }
        val config = File(imported, "config.yaml").apply { writeText("synthetic source") }
        val runtime = File(root, "runtime.yaml").apply { writeText("synthetic verified runtime") }
        val sourceDigest = RustNodeShares.digestFile(config)!!
        val runtimeDigest = RustNodeShares.digestFile(runtime)!!
        val server = ServerSocket(0, 32, InetAddress.getByAddress(byteArrayOf(127,0,0,1)))
        @Volatile var ep: RustControllerEndpoint? = RustControllerEndpoint(server.localPort, "fixture-token")
        @Volatile var snapshot = initial
        @Volatile var now = 0L
        @Volatile var duringExport: (() -> Unit)? = null
        val queryCalls = java.util.concurrent.atomic.AtomicInteger()
        val exportCalls = java.util.concurrent.atomic.AtomicInteger()
        val auths = CopyOnWriteArrayList<String>()
        val requests = CopyOnWriteArrayList<String>()
        val row = "a".repeat(64)
        val uri = "hysteria2://synthetic@example.invalid:443#Shared%20node"
        private val http = RustControlHttp { ep }
        val shares = RustNodeShares(
            { ep },
            { endpoint, budget ->
                http.request(endpoint, "GET", "/proxies", timeoutMillis = budget).getValue("proxies").jsonObject
            },
            { path, group, name, digest ->
                check(path == imported.canonicalFile && group == "manual" && name == "leaf" && digest == sourceDigest)
                queryCalls.incrementAndGet()
                row
            },
            { path, group, name, digest, rowDigest ->
                check(path == imported.canonicalFile && group == "manual" && name == "leaf" &&
                    digest == sourceDigest && rowDigest == row)
                exportCalls.incrementAndGet()
                duringExport?.invoke()
                uri
            },
            { now },
        )
        val client = RustControlClient(shares) { ep }

        init {
            thread(isDaemon = true) {
                while (!server.isClosed) {
                    val socket = try { server.accept() } catch (_: java.io.IOException) { break }
                    thread(isDaemon = true) {
                        socket.use {
                            val input = it.getInputStream().bufferedReader()
                            val req = input.readLine() ?: return@thread
                            val path = req.split(' ')[1]
                            requests.add(path)
                            while (true) {
                                val line = input.readLine()
                                if (line.isNullOrEmpty()) break
                                if (line.startsWith("Authorization:")) auths.add(line.substringAfter(':').trim())
                            }
                            val body = when (path) {
                                "/proxies" -> snapshot
                                "/providers/proxies" -> """{"providers":{}}"""
                                else -> "{}"
                            }.toByteArray(Charsets.UTF_8)
                            it.getOutputStream().apply {
                                write("HTTP/1.0 200 OK\r\nContent-Length: ${body.size}\r\n\r\n".toByteArray(Charsets.US_ASCII))
                                write(body)
                                flush()
                            }
                        }
                    }
                }
            }
        }

        fun bind(receiptDigest: String = runtimeDigest) {
            val receipt = RustStartedConfigReceipt(requireNotNull(ep), receiptDigest)
            // Actual Rust startup securely deletes this private copy before the
            // caller registers its successful in-memory startup receipt.
            assertTrue(runtime.delete())
            shares.bind(receipt, imported, sourceDigest, runtimeDigest)
        }
        fun id() = client.queryGroup("manual", ProxySort.Default).proxies.single().nodeShareId
        fun query(id: String) = shares.query(imported, "manual", id)
        fun export(id: String, token: String) = shares.export(imported, "manual", id, token)
        override fun close() {
            shares.clear()
            ep = null
            server.close()
            root.deleteRecursively()
        }
    }

    @Test fun onlyRealFileSnapshotProducesOpaqueIdAndOneConfirmedUri() {
        Fixture(proxies()).use { f ->
            assertEquals("", f.id()) // no successful and authorized start binding
            f.bind()
            assertFalse(f.runtime.exists())
            val id = f.id()
            assertTrue(id.isNotBlank())
            assertEquals(id, f.id())
            val ticket = f.query(id)
            assertTrue(ticket.isNotBlank())
            assertFalse(ticket.contains("example.invalid"))
            assertEquals(1,f.queryCalls.get())
            assertEquals(0,f.exportCalls.get())
            assertEquals(f.uri, f.export(id,ticket))
            assertEquals("",f.export(id,ticket))
            assertEquals(1,f.exportCalls.get())
            assertTrue(f.auths.all { it == "Bearer fixture-token" })
        }
    }

    @Test fun newerWrongAndExpiredTicketNeverExportAndAreConsumed() {
        Fixture(proxies()).use { f ->
            f.bind(); val id=f.id()
            val first=f.query(id)
            val second=f.query(id)
            assertNotEquals(first,second)
            assertEquals("",f.export(id,first))
            assertEquals("",f.export(id,second))
            val wrong=f.query(id)
            assertEquals("",f.export(id,"wrong"))
            assertEquals("",f.export(id,wrong))
            val expired=f.query(id)
            f.now += TimeUnit.SECONDS.toNanos(61)
            assertEquals("",f.export(id,expired))
            assertEquals(0,f.exportCalls.get())
        }
    }

    @Test fun sourceAndEndpointReplacementRevokeOutstandingTicket() {
        Fixture(proxies()).use { f ->
            f.bind(); val id=f.id()
            val token=f.query(id)
            f.config.writeText("new synthetic source")
            assertEquals("",f.export(id,token))
            f.config.writeText("synthetic source")
            assertEquals("",f.export(id,token))

            val next2=f.query(id)
            assertTrue(next2.isNotEmpty())
            f.ep=RustControllerEndpoint(f.server.localPort,"new-fixture-token")
            assertEquals("",f.export(id,next2))
            assertEquals("",f.id())
            assertEquals(0,f.exportCalls.get())
        }
    }

    @Test fun mismatchedPreparedStartupDigestCannotRegisterIdsEvenWithMatchingSource() {
        Fixture(proxies()).use { f ->
            f.bind(receiptDigest = "b".repeat(64))
            assertFalse(f.runtime.exists())
            assertEquals("",f.id())
            assertEquals("",f.query("fixture-forged-id"))
            assertEquals(0,f.queryCalls.get())
            assertEquals(0,f.exportCalls.get())
        }
    }

    @Test fun directMembershipProviderAndGroupSelectionChangesFailClosed() {
        Fixture(proxies()).use { f ->
            f.bind(); val id=f.id()
            val selected=f.query(id)
            f.snapshot=proxies(now="different")
            assertEquals("",f.export(id,selected))
            f.snapshot=proxies()
            val duplicate=f.query(id)
            f.snapshot=proxies(members="""["leaf","leaf"]""")
            assertEquals("",f.export(id,duplicate))
            f.snapshot=proxies()
            val provider=f.query(id)
            f.snapshot=proxies(provider="fixture-provider")
            assertEquals("",f.export(id,provider))
            f.snapshot=proxies(leafType="AnyTLS")
            assertEquals("",f.query(id))
            f.snapshot=proxies(leafType="Vless")
            assertEquals("", f.id()) // Rust VLESS lacks a proven lossless URI encoding.
            assertEquals(0,f.exportCalls.get())
        }
    }

    @Test fun invalidationRevokesOldIdAndChangesDuringExportSuppressUri() {
        Fixture(proxies()).use { f ->
            f.bind(); val old=f.id(); val ticket=f.query(old)
            f.shares.invalidate()
            assertEquals("",f.export(old,ticket))
            assertEquals("",f.query(old))
            val replacement=f.id()
            assertNotEquals(old,replacement)
            val next=f.query(replacement)
            f.duringExport={ f.snapshot=proxies(now="different") }
            assertEquals("",f.export(replacement,next)) // a sensitive helper result is never returned for stale context
            assertEquals(1,f.exportCalls.get())
            assertEquals("",f.export(replacement,next))
        }
    }
}
