package com.github.kr328.clash.service

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/**
 * The same runtime which may acquire a TUN or loopback listener always releases
 * it. A launched module is not a valid owner of a resource acquired by its
 * parent: it may be cancelled before the body (and its finally) ever executes.
 */
internal suspend fun <T> withTunLifetime(close: () -> Unit, block: suspend () -> T): T {
    try {
        return block()
    } finally {
        withContext(NonCancellable) { close() }
    }
}
