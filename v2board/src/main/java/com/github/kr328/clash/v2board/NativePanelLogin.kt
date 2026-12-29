package com.github.kr328.clash.v2board

import okhttp3.Call
import okhttp3.FormBody
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.Response
import okio.BufferedSink
import java.util.concurrent.atomic.AtomicBoolean

/** The upstream V2Board password endpoint is stateless and returns data.auth_data.
 * It is not a substitute for a server-required verification challenge. */
internal object NativePanelLogin {
    const val PATH = "/api/v1/passport/auth/login"

    // Per-request exchange fence. The dedicated HTTP client rejects any
    // second network exchange even if an HTTP follow-up was proposed.
    internal class Exchange(val origin: String, val apiOrigin: String) {
        private val started = AtomicBoolean(false)
        fun claim(): Boolean = started.compareAndSet(false, true)
    }

    fun email(input: String): String {
        check(input.length <= 1024) { "panel:credentials" }
        val normalized = input.trim()
        val at = normalized.indexOf('@')
        check(normalized.isNotEmpty() && normalized.toByteArray(Charsets.UTF_8).size <= 320 &&
            normalized.none { it.isWhitespace() || it.isISOControl() } &&
            at > 0 && at == normalized.lastIndexOf('@') && at < normalized.lastIndex) { "panel:credentials" }
        return normalized
    }

    fun request(origin: String, apiOrigin: String, configuredOrigins: Set<String>,
                email: String, password: String): Request {
        check(origin in configuredOrigins && PanelEndpoints.isBound(origin, apiOrigin)) { "panel:browser-required" }
        val account = this.email(email)
        // Passwords are sent exactly as typed; don't trim or rewrite them.
        check(password.length in 1..4096 && password.toByteArray(Charsets.UTF_8).size <= 4096 &&
            '\u0000' !in password) { "panel:credentials" }
        val form = FormBody.Builder().add("email", account).add("password", password).build()
        // Even HTTP 503/Retry-After may otherwise be followed by OkHttp. A
        // one-shot login body avoids sending a second password attempt.
        val oneShot = object : RequestBody() {
            override fun contentType() = form.contentType()
            override fun contentLength() = form.contentLength()
            override fun isOneShot() = true
            override fun writeTo(sink: BufferedSink) = form.writeTo(sink)
            override fun toString() = "NativePanelLoginBody(redacted)"
        }
        return Request.Builder().url(apiOrigin + PATH)
            .header("Accept", "application/json")
            .header("Cache-Control", "no-store")
            .tag(Exchange::class.java, Exchange(origin, apiOrigin))
            .post(oneShot).build()
    }

    private fun failureFor(code: Int): String? = when (code) {
        in 200..299 -> null
        400, 401, 422 -> "panel:credentials"
        403, 404, 405, in 300..399 -> "panel:browser-required"
        429 -> "panel:rate-limit"
        // Standard V2Board reports an invalid password, suspension and its
        // own password rate limiter using HTTP 500. Do not pretend to know
        // which happened; do not surface localized/untrusted response bodies.
        else -> "panel:login-rejected"
    }

    fun candidate(raw: Any?): String {
        val value = raw as? String ?: error("panel:invalid")
        check(value.isNotEmpty() && value.length <= 16384 && value == value.trim() &&
            value.all { it.code in 32..126 } && value.first() !in "\"'" && value.last() !in "\"'") { "panel:invalid" }
        return value
    }

    fun requireAccount(expected: String, returned: Any?) {
        // Upstream authenticated user/info always supplies the email. A
        // missing identity cannot authorize this native account login.
        check(returned is String && returned.trim().equals(expected, ignoreCase = true)) { "panel:account-mismatch" }
    }

    suspend fun fetch(factory: Call.Factory, request: Request, readAuth: (Response) -> Any?): String =
        executePanelHttp(factory, request) { response ->
            failureFor(response.code)?.let { error(it) }
            candidate(readAuth(response))
        }
}
