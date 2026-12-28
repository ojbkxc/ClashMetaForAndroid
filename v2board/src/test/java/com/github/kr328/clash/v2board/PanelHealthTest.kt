package com.github.kr328.clash.v2board

import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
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

class PanelHealthTest {
    private val first = "https://first.invalid"
    private val second = "https://second.invalid"
    private val shared = "https://shared.invalid"

    private class Body : ResponseBody() {
        var closed = false
        private val input = object : ForwardingSource(Buffer().writeUtf8("fixture")) {
            override fun close() {
                closed = true
                super.close()
            }
        }.buffer()
        override fun contentType(): MediaType? = null
        override fun contentLength(): Long = 7
        override fun source(): BufferedSource = input
    }

    private class Factory : Call.Factory {
        val started = Channel<ControlledCall>(Channel.UNLIMITED)
        val requests = mutableListOf<Request>()
        override fun newCall(request: Request): Call {
            requests += request
            return ControlledCall(request, started)
        }
    }

    private class ControlledCall(private val input: Request, private val started: Channel<ControlledCall>) : Call {
        private lateinit var callback: Callback
        private var cancelled = false
        override fun request(): Request = input
        override fun execute(): Response = error("No synchronous requests")
        override fun enqueue(responseCallback: Callback) {
            callback = responseCallback
            check(started.trySend(this).isSuccess)
        }
        override fun cancel() { cancelled = true }
        override fun isExecuted(): Boolean = ::callback.isInitialized
        override fun isCanceled(): Boolean = cancelled
        override fun timeout(): Timeout = Timeout.NONE
        override fun clone(): Call = ControlledCall(input, started)
        fun respond(code: Int = 200, contentType: String = "application/json"): Body {
            val body = Body()
            callback.onResponse(this, Response.Builder()
                .request(input).protocol(Protocol.HTTP_1_1).code(code).message("fixture")
                .header("Content-Type", contentType).body(body).build())
            return body
        }
    }

    private suspend fun Factory.startedByHost(count: Int): Map<String, ControlledCall> =
        withTimeout(2_000L) {
            List(count) { started.receive() }.associateBy { it.request().url.host }
        }

    private fun validApi(response: Response): Boolean = response.body?.string() == "fixture"

    @Test fun preferredSuccessCancelsSlowerCandidateAndClosesLateBody() = runBlocking {
        val factory = Factory()
        val selection = async {
            findHealthyPanel(listOf(first to first, second to second), factory, ::validApi)
        }
        val calls = factory.startedByHost(2)
        assertTrue(calls.values.all {
            it.request().header("Authorization") == null && it.request().url.encodedPath == "/api/v1/guest/comm/config"
        })
        assertTrue(calls.getValue("first.invalid").respond().closed)
        assertEquals(first, withTimeout(2_000L) { selection.await() })
        val slow = calls.getValue("second.invalid")
        assertTrue(slow.isCanceled())
        assertTrue(slow.respond().closed)
    }

    @Test fun earlierCandidateRetainsPriorityAndFailureFallsBack() = runBlocking {
        val factory = Factory()
        val selection = async {
            findHealthyPanel(listOf(first to first, second to second), factory, ::validApi)
        }
        val calls = factory.startedByHost(2)
        assertTrue(calls.getValue("second.invalid").respond().closed)
        yield()
        assertFalse(selection.isCompleted)
        assertTrue(calls.getValue("first.invalid").respond(503).closed)
        assertEquals(second, withTimeout(2_000L) { selection.await() })
    }

    @Test fun sharedBackendCheckedOnceAndFrontendStillRequired() = runBlocking {
        val factory = Factory()
        val selection = async {
            findHealthyPanel(listOf(first to shared, second to shared), factory, ::validApi)
        }
        val backend = factory.startedByHost(1).getValue("shared.invalid")
        assertTrue(backend.respond().closed)
        val pages = factory.startedByHost(2)
        assertTrue(pages.values.all { it.request().url.encodedPath == "/" && it.request().header("Accept") == "text/html" })
        assertTrue(pages.getValue("first.invalid").respond(contentType = "application/json").closed)
        assertTrue(pages.getValue("second.invalid").respond(contentType = "text/html").closed)
        assertEquals(second, withTimeout(2_000L) { selection.await() })
        assertEquals(1, factory.requests.count { it.url.host == "shared.invalid" })
    }

    @Test fun screenCancellationCancelsEachOutstandingCall() = runBlocking {
        val factory = Factory()
        val selection = async {
            findHealthyPanel(listOf(first to first, second to second), factory, ::validApi)
        }
        val calls = factory.startedByHost(2)
        selection.cancelAndJoin()
        assertTrue(calls.values.all { it.isCanceled() && it.respond().closed })
    }

    @Test fun failedApiDoesNotStartFrontendAndSelectionCannotLeakAcrossRuns() = runBlocking {
        val factory = Factory()
        val firstRun = async {
            findHealthyPanel(listOf(first to shared, second to shared), factory, ::validApi)
        }
        assertTrue(factory.startedByHost(1).getValue("shared.invalid").respond(503).closed)
        assertNull(withTimeout(2_000L) { firstRun.await() })
        assertEquals(1, factory.requests.size)

        val secondRun = async { findHealthyPanel(listOf(shared to shared), factory, ::validApi) }
        assertTrue(factory.startedByHost(1).getValue("shared.invalid").respond().closed)
        assertEquals(shared, withTimeout(2_000L) { secondRun.await() })
        assertEquals(2, factory.requests.size)
    }
}
