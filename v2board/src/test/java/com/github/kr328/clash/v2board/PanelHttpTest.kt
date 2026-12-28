package com.github.kr328.clash.v2board

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.runBlocking
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType
import okhttp3.Protocol
import okhttp3.Request
import okhttp3.Response
import okhttp3.ResponseBody
import okio.Buffer
import okio.BufferedSource
import okio.ForwardingSource
import okio.Timeout
import okio.buffer
import org.junit.Assert.*
import org.junit.Test

class PanelHttpTest {
    private val request = Request.Builder().url("https://example.invalid/fixture").build()

    private class ControlledCall(private val input: Request) : Call, Call.Factory {
        lateinit var callback: Callback
        var cancelled = false
        override fun request(): Request = input
        override fun execute(): Response = error("No synchronous requests")
        override fun enqueue(responseCallback: Callback) { callback = responseCallback }
        override fun cancel() { cancelled = true }
        override fun isExecuted(): Boolean = ::callback.isInitialized
        override fun isCanceled(): Boolean = cancelled
        override fun timeout(): Timeout = Timeout.NONE
        override fun clone(): Call = ControlledCall(input)
        override fun newCall(request: Request): Call = this
    }

    private class ObservedBody : ResponseBody() {
        var closed = false
        private val bodySource = object : ForwardingSource(Buffer().writeUtf8("fixture")) {
            override fun close() { closed = true; super.close() }
        }.buffer()
        override fun contentType(): MediaType? = null
        override fun contentLength(): Long = 7
        override fun source(): BufferedSource = bodySource
    }

    private fun response(body: ObservedBody) = Response.Builder()
        .request(request)
        .protocol(Protocol.HTTP_1_1)
        .code(200)
        .message("OK")
        .body(body)
        .build()

    @Test fun successfulResponseIsConsumedAndClosed() = runBlocking {
        val call = ControlledCall(request)
        val pending = async(start = CoroutineStart.UNDISPATCHED) {
            executePanelHttp(call, request) { it.body!!.string() }
        }
        val body = ObservedBody()
        call.callback.onResponse(call, response(body))
        assertEquals("fixture", pending.await())
        assertTrue(body.closed)
        assertFalse(call.cancelled)
    }

    @Test fun destroyedOwnerCancelsActualCallAndClosesLateResponse() = runBlocking {
        val call = ControlledCall(request)
        var consumed = false
        val pending = async(start = CoroutineStart.UNDISPATCHED) {
            executePanelHttp(call, request) { consumed = true }
        }
        assertTrue(call.isExecuted())
        pending.cancelAndJoin()
        assertTrue(call.cancelled)
        val body = ObservedBody()
        call.callback.onResponse(call, response(body))
        assertTrue(body.closed)
        assertFalse(consumed)
    }
}
