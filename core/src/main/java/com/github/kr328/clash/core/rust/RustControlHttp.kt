package com.github.kr328.clash.core.rust

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.FilterInputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import java.net.Proxy
import java.net.URLEncoder
import java.util.Locale
import java.util.concurrent.TimeUnit

/** Never include server bodies, URLs, auth tokens or node credentials in exceptions. */
class RustControlException(val code: String, val status: Int = 0) : IOException("Rust controller: $code")

internal fun controlError(code: String): Nothing = throw RustControlException(code)

internal fun controlEncode(value: String): String =
    URLEncoder.encode(value, "UTF-8").replace("+", "%20")

internal fun controlSegment(name: String): String {
    if (name.isEmpty() || name == "." || name == ".." || name.length > 1024 ||
        name.any { it < ' ' || it == '\u007f' }) controlError("invalid_name")
    return controlEncode(name)
}

/** A deliberately finite subset of HTTP/1.0. All supported Axum routes return fixed JSON or
 * 204. Never follow Location, negotiate upgrades, consult system proxies, cookies or DNS.
 * Open-ended feeds (traffic/logs), chunked and compressed bodies are not accepted here. */
internal class RustControlHttp(private val active: () -> RustControllerEndpoint?) {
    fun request(
        ep: RustControllerEndpoint,
        method: String,
        path: String,
        payload: JsonObject? = null,
        maxBodyBytes: Int = MAX_BODY,
        timeoutMillis: Long = 8_000L,
        checkpoint: () -> Unit = {},
    ): JsonObject {
        if (active() !== ep) controlError("engine_changed")
        if (method !in setOf("GET", "PUT", "PATCH") || !path.startsWith("/") ||
            path.length > 24576 || path.any { it.code !in 33..126 }) controlError("invalid_request")
        if (ep.port !in 1..65535 || ep.token.length !in 1..512 ||
            ep.token.any { it.code !in 33..126 }) controlError("invalid_endpoint")
        if (maxBodyBytes !in 1..MAX_BODY || timeoutMillis !in 1..8_000L) controlError("invalid_request")
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMillis)
        fun timeout(): Int = TimeUnit.NANOSECONDS.toMillis(deadline - System.nanoTime()).let {
            if (Thread.currentThread().isInterrupted) controlError("interrupted")
            if (active() !== ep) controlError("engine_changed")
            checkpoint()
            if (it <= 0) controlError("timeout")
            it.toInt()
        }
        try {
            Socket(Proxy.NO_PROXY).use { sock ->
                sock.connect(InetSocketAddress(InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)), ep.port), minOf(1200, timeout()))
                if (active() !== ep) controlError("engine_changed")
                val body = payload?.toString()?.toByteArray(Charsets.UTF_8) ?: byteArrayOf()
                if (body.size > 8192) controlError("invalid_request")
                val header = buildString {
                    append("$method $path HTTP/1.0\r\nHost: 127.0.0.1:${ep.port}\r\n")
                    append("Authorization: Bearer ${ep.token}\r\nAccept: application/json\r\nConnection: close\r\n")
                    if (method != "GET") append("Content-Type: application/json\r\nContent-Length: ${body.size}\r\n")
                    append("\r\n")
                }
                sock.getOutputStream().apply {
                    write(header.toByteArray(Charsets.US_ASCII))
                    if (body.isNotEmpty()) write(body)
                    flush()
                }
                val stream = BufferedInputStream(object : FilterInputStream(sock.getInputStream()) {
                    override fun read(buffer: ByteArray, offset: Int, length: Int): Int {
                        while (true) {
                            sock.soTimeout = minOf(150, timeout())
                            try {
                                return super.read(buffer, offset, length)
                            } catch (_: java.net.SocketTimeoutException) {
                                // Retry only a stalled read, within the original deadline. Check
                                // cancellation and engine identity on every wait, never resend.
                                timeout()
                            }
                        }
                    }
                    override fun read(): Int {
                        while (true) {
                            sock.soTimeout = minOf(150, timeout())
                            try {
                                return super.read()
                            } catch (_: java.net.SocketTimeoutException) {
                                timeout()
                            }
                        }
                    }
                })
                var headerBytes = 0
                fun line(): String {
                    val bytes = ByteArrayOutputStream()
                    while (true) {
                        if (++headerBytes > 16384) controlError("invalid_headers")
                        when (val c = stream.read()) {
                            -1 -> controlError("truncated")
                            10 -> return bytes.toString("US-ASCII").removeSuffix("\r")
                            else -> bytes.write(c)
                        }
                    }
                }
                val status = line().split(' ', limit = 3)
                if (status.firstOrNull() !in setOf("HTTP/1.0", "HTTP/1.1")) controlError("invalid_http")
                val number = status.getOrNull(1)?.toIntOrNull() ?: controlError("invalid_http")
                if (number !in 200..299) throw RustControlException("http_$number", number)
                var size: Int? = null
                while (true) {
                    val h = line()
                    if (h.isEmpty()) break
                    if (':' !in h) controlError("invalid_headers")
                    val value = h.substringAfter(':').trim()
                    when (h.substringBefore(':').lowercase(Locale.ROOT)) {
                        "content-length" -> {
                            val length = value.toIntOrNull() ?: controlError("invalid_size")
                            if (size != null || length !in 0..maxBodyBytes) controlError("invalid_size")
                            size = length
                        }
                        "transfer-encoding", "content-encoding" -> controlError("unsupported_encoding")
                    }
                }
                val result = if (number == 204) {
                    if (method == "GET" || (size ?: 0) != 0) controlError("unexpected_response")
                    JsonObject(emptyMap())
                } else {
                    if (number != 200 || method != "GET") controlError("unexpected_response")
                    val length = size ?: controlError("missing_size")
                    val bytes = ByteArray(length)
                    var n = 0
                    while (n < length) {
                        val read = stream.read(bytes, n, length - n)
                        if (read < 0) controlError("truncated")
                        n += read
                    }
                    val text = try {
                        Charsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(bytes)).toString()
                    } catch (_: java.nio.charset.CharacterCodingException) {
                        controlError("invalid_json")
                    }
                    // Bound nesting before invoking the recursive JSON decoder.
                    var depth = 0; var quoted = false; var escaped = false
                    for (c in text) {
                        if (escaped) escaped = false
                        else if (quoted && c == '\\') escaped = true
                        else if (c == '"') quoted = !quoted
                        else if (!quoted && (c == '{' || c == '[') && ++depth > 48) controlError("invalid_json")
                        else if (!quoted && (c == '}' || c == ']')) depth--
                    }
                    Json.parseToJsonElement(text) as? JsonObject ?: controlError("invalid_json")
                }
                timeout()
                return result
            }
        } catch (e: RustControlException) { throw e }
        catch (_: java.net.SocketTimeoutException) { controlError("timeout") }
        catch (_: IOException) { controlError("transport") }
        catch (_: IllegalArgumentException) { controlError("invalid_json") }
    }

    companion object { private const val MAX_BODY = 12 * 1024 * 1024 }
}
