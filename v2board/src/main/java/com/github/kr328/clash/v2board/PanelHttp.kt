package com.github.kr328.clash.v2board

import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Request
import okhttp3.Response
import java.io.IOException

/** Tie actual socket and response ownership to the requesting coroutine. */
internal suspend fun <T> executePanelHttp(
    factory: Call.Factory, request: Request, consume: (Response) -> T,
): T = suspendCancellableCoroutine { continuation ->
    val call = factory.newCall(request)
    continuation.invokeOnCancellation { call.cancel() }
    if (!continuation.isActive) return@suspendCancellableCoroutine
    call.enqueue(object : Callback {
        override fun onFailure(call: Call, e: IOException) {
            continuation.resumeWith(Result.failure(e))
        }

        override fun onResponse(call: Call, response: Response) {
            // Always close a late response. Its body must not outlive the callback.
            val result = runCatching {
                response.use {
                    if (!continuation.isActive) throw IOException("Panel request cancelled")
                    consume(it)
                }
            }
            continuation.resumeWith(result)
        }
    })
}
