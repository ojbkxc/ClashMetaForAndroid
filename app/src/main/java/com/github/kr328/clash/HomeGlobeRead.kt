package com.github.kr328.clash

import com.github.kr328.clash.service.remote.HomeRegionRead
import kotlinx.coroutines.delay

/** Retry only transient failures, never keep a service lock or queue a worker. */
internal suspend fun readHomeGlobe(
    current: () -> Boolean,
    wait: suspend (Long) -> Unit = { delay(it) },
    read: suspend () -> String?,
): String? {
    var pause = 250L
    var retriedTransport = false
    while (current()) {
        val response = read()
        if (!current()) return null
        when (response) {
            HomeRegionRead.BUSY -> Unit
            null -> {
                if (retriedTransport) return null
                retriedTransport = true
            }
            else -> return response
        }
        if (pause > 2000L) return null
        wait(pause)
        pause *= 2
    }
    return null
}
