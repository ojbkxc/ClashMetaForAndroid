package com.github.kr328.clash.v2board

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.runBlocking
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.Buffer
import okio.Timeout
import org.junit.Assert.*
import org.junit.Test

class NativePanelLoginTest {
    private val frontend = PanelEndpoints.LXSEEK_FRONTEND
    private val backend = PanelEndpoints.LXSEEK_API
    private val email = "fixture+test@example.invalid"
    private val password = " leading &+= trailing 密码 "

    private fun request() = NativePanelLogin.request(frontend, backend, setOf(frontend), " $email ", password)

    @Test fun requestUsesOnlyTheReviewedEndpointAndOneShotEncodedBody() {
        val req = request()
        assertEquals("POST", req.method)
        assertEquals("$backend/api/v1/passport/auth/login", req.url.toString())
        assertNull(req.url.query)
        assertNull(req.header("Authorization"))
        assertNull(req.header("Cookie"))
        assertEquals("application/json", req.header("Accept"))
        assertEquals("no-store", req.header("Cache-Control"))
        val body = requireNotNull(req.body)
        assertTrue(body.isOneShot())
        val sink = Buffer()
        body.writeTo(sink)
        val form = sink.readUtf8().split('&').associate { item ->
            item.substringBefore('=') to java.net.URLDecoder.decode(item.substringAfter('='), "UTF-8")
        }
        assertEquals(mapOf("email" to email, "password" to password), form)
        val exchange = requireNotNull(req.tag(NativePanelLogin.Exchange::class.java))
        assertTrue(exchange.claim())
        assertFalse(exchange.claim())
        assertTrue(requireNotNull(request().tag(NativePanelLogin.Exchange::class.java)).claim())
        assertFalse(body.toString().contains(password))
        assertFalse(req.toString().contains(email))
    }

    @Test fun untrustedOriginAndInvalidCredentialsNeverProduceARequest() {
        for ((origin, api) in listOf(frontend to frontend, frontend to "$backend:8443",
            frontend to "$backend/login", frontend to "https://not-this-panel.invalid",
            frontend to backend.replace("https://", "http://"), "https://other.invalid" to backend)) {
            assertEquals("panel:browser-required", runCatching {
                NativePanelLogin.request(origin, api, setOf(frontend), email, password)
            }.exceptionOrNull()?.message)
        }
        for ((account, pass) in listOf("missing-at" to password, "@example.invalid" to password,
            "a@@example.invalid" to password, "a\n@example.invalid" to password,
            "${"界".repeat(120)}@example.invalid" to password, email to "", email to "x\u0000y",
            email to "界".repeat(1400))) {
            assertEquals("panel:credentials", runCatching {
                NativePanelLogin.request(frontend, backend, setOf(frontend), account, pass)
            }.exceptionOrNull()?.message)
        }
    }

    @Test fun candidatesAndIdentityAreStrictlyBoundToVerifiedAccount() {
        val candidate = "fixture.token/value+=="
        assertEquals(candidate, NativePanelLogin.candidate(candidate))
        for (value in listOf(null, 123, "", " ", "fixture\nother", "fixture\u007f", "\"fixture\"",
            " fixture ", "界", "x".repeat(16385))) {
            assertEquals("panel:invalid", runCatching { NativePanelLogin.candidate(value) }.exceptionOrNull()?.message)
        }
        NativePanelLogin.requireAccount(email, email.uppercase(java.util.Locale.ROOT))
        for (response in listOf(null, "", "other@example.invalid", 1)) {
            assertEquals("panel:account-mismatch",
                runCatching { NativePanelLogin.requireAccount(email, response) }.exceptionOrNull()?.message)
        }
    }

    private class FakeCall(private val req: Request) : Call, Call.Factory {
        lateinit var callback: Callback
        var attempts = 0
        var cancelled = false
        override fun request() = req
        override fun execute(): Response = error("No sync calls")
        override fun enqueue(responseCallback: Callback) { callback = responseCallback; attempts++ }
        override fun cancel() { cancelled = true }
        override fun isExecuted() = attempts != 0
        override fun isCanceled() = cancelled
        override fun timeout(): Timeout = Timeout.NONE
        override fun clone(): Call = FakeCall(req)
        override fun newCall(request: Request): Call { assertSame(req, request); return this }
        fun respond(code: Int) = callback.onResponse(this, Response.Builder().request(req)
            .protocol(Protocol.HTTP_1_1).code(code).message("fixture")
            .header("Location", "https://other.invalid/fixture")
            .body("fixture".toResponseBody()).build())
    }

    @Test fun challengeRedirectAndRateLimitAreNeverFollowedOrParsed() = runBlocking {
        for ((code, reason) in mapOf(302 to "panel:browser-required", 403 to "panel:browser-required",
            404 to "panel:browser-required", 400 to "panel:credentials", 401 to "panel:credentials",
            422 to "panel:credentials", 429 to "panel:rate-limit", 500 to "panel:login-rejected",
            503 to "panel:login-rejected")) {
            val request = request()
            val call = FakeCall(request)
            var parsed = false
            val result = async(start = CoroutineStart.UNDISPATCHED) {
                runCatching { NativePanelLogin.fetch(call, request) { parsed = true; "fixture" } }
            }
            call.respond(code)
            assertEquals(reason, result.await().exceptionOrNull()?.message)
            assertFalse(parsed)
            assertEquals(1, call.attempts)
        }
    }

    @Test fun successfulCandidateRequiresActualStringAndCancelledOwnerGetsNothing() = runBlocking {
        val request = request()
        val call = FakeCall(request)
        val pending = async(start = CoroutineStart.UNDISPATCHED) {
            NativePanelLogin.fetch(call, request) { "fixture" }
        }
        call.respond(200)
        assertEquals("fixture", pending.await())
        val second = FakeCall(request)
        var parsed = false
        val cancelled = async(start = CoroutineStart.UNDISPATCHED) {
            NativePanelLogin.fetch(second, request) { parsed = true; "fixture" }
        }
        cancelled.cancelAndJoin()
        assertTrue(second.cancelled)
        second.respond(200)
        assertFalse(parsed)
    }
}
