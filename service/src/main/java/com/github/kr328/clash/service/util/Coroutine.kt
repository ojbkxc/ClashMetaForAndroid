package com.github.kr328.clash.service.util

import com.github.kr328.clash.common.log.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull

private const val CANCEL_JOIN_TIMEOUT_MS = 5_000L

fun CoroutineScope.cancelAndJoinBlocking() {
    val scope = this

    runBlocking {
        scope.coroutineContext.job.cancel()
        val finished = withTimeoutOrNull(CANCEL_JOIN_TIMEOUT_MS) {
            scope.coroutineContext.job.join()
        }
        if (finished == null) {
            Log.w("cancelAndJoinBlocking timed out after ${CANCEL_JOIN_TIMEOUT_MS}ms")
        }
    }
}