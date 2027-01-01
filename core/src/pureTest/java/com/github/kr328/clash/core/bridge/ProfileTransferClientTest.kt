package com.github.kr328.clash.core.bridge

import okhttp3.Dns
import okhttp3.Request
import org.junit.Assert.*
import org.junit.Test
import java.io.IOException
import java.io.Closeable
import java.net.InetAddress
import java.security.KeyStore
import java.util.Base64
import java.util.concurrent.atomic.AtomicInteger
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLServerSocket
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager
import kotlin.concurrent.thread

class ProfileTransferClientTest {
    private class Fixture(val answer: String?) : Closeable {
        val requests = AtomicInteger()
        private val password = "fixture".toCharArray()
        private val identity = KeyStore.getInstance("PKCS12").apply {
            load(Base64.getDecoder().decode(TEST_IDENTITY).inputStream(), password)
        }
        private val keys = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply {
            init(identity, password)
        }
        private val trust = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm()).apply {
            init(identity)
        }
        private val context = SSLContext.getInstance("TLS").apply { init(keys.keyManagers, trust.trustManagers, null) }
        private val server = context.serverSocketFactory.createServerSocket(0, 8, InetAddress.getByName("127.0.0.1")) as SSLServerSocket
        val client = profileTransferClientBuilder()
            .sslSocketFactory(context.socketFactory, trust.trustManagers.single() as X509TrustManager)
            .dns(object : Dns { override fun lookup(hostname: String) = listOf(InetAddress.getByName("127.0.0.2"), InetAddress.getByName("127.0.0.1")) })
            .build()
        init {
            thread(isDaemon = true) {
                while (!server.isClosed) {
                    val socket = try { server.accept() } catch (_: IOException) { break }
                    socket.use {
                        try {
                            it.soTimeout = 3000
                            val reader = it.getInputStream().bufferedReader()
                            if (reader.readLine()?.startsWith("GET ") != true) return@use
                            while (!reader.readLine().isNullOrEmpty()) { }
                            requests.incrementAndGet()
                            if (answer != null) it.getOutputStream().write(answer.toByteArray(Charsets.US_ASCII))
                        } catch (_: IOException) { }
                    }
                }
            }
        }
        fun call(guard: ProfileAttemptGuard) = client.newCall(Request.Builder()
            .url("https://fixture.invalid:${server.localPort}/private")
            .tag(ProfileAttemptGuard::class.java, guard)
            .header("Connection", "close").build())
        override fun close() { server.close(); client.connectionPool.evictAll() }
    }

    @Test fun fallsBackBeforeSendingAndKeepsSingleRequest() {
        Fixture("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK").use { fixture ->
            val guard = ProfileAttemptGuard()
            fixture.call(guard).execute().use { assertEquals("OK", it.body!!.string()) }
            assertEquals(1, fixture.requests.get())
            assertEquals(200, guard.responseCode.get())
        }
    }

    @Test fun httpRecoveryCannotResendAnAlreadyDispatchedRequest() {
        for (status in listOf(408, 503)) Fixture("HTTP/1.1 $status Error\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").use { fixture ->
            val guard = ProfileAttemptGuard()
            try { fixture.call(guard).execute().use { assertEquals(status, it.code) } } catch (_: IOException) { }
            assertEquals(status, guard.responseCode.get())
            assertEquals(1, fixture.requests.get())
        }
    }

    @Test fun eofAfterRequestNeverTriggersAnotherGet() {
        Fixture(null).use { fixture ->
            val guard = ProfileAttemptGuard()
            assertThrows(IOException::class.java) { fixture.call(guard).execute().close() }
            assertEquals(1, fixture.requests.get())
        }
    }

    companion object {
        // Test-only loopback TLS identity, generated for fixture.invalid; no product key.
        private const val TEST_IDENTITY = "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"
    }
}
