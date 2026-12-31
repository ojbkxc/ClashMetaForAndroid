package com.github.kr328.clash.service

import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/**
 * The same runtime which may acquire a TUN or loopback listener always releases
 * it. A launched module is not a valid owner of a resource acquired by its
 * parent: it may be cancelled before the body (and its finally) ever executes.
 */
internal suspend fun <T> withTunLifetime(
    close: () -> Unit,
    preservePrimary: Boolean = false,
    recordCleanupFailure: () -> Unit = {},
    block: suspend () -> T,
): T {
    var primary: Throwable? = null
    try {
        return block()
    } catch (e: Throwable) {
        primary = e
        throw e
    } finally {
        withContext(NonCancellable) {
            cleanupPreservingRustPrimary(primary, preservePrimary, recordCleanupFailure, close)
        }
    }
}

/** Keep the primary (including cancellation/fatal Error) on the Rust failure path.
 * Secondary ordinary cleanup errors are replaced only by a finite marker. */
internal fun cleanupPreservingRustPrimary(
    primary: Throwable?,
    enabled: Boolean,
    record: () -> Unit,
    cleanup: () -> Unit,
) {
    if (!enabled || primary == null) {
        cleanup()
        return
    }
    fun failed() {
        primary.addSuppressed(IllegalStateException("vpn:rust:runtime"))
        try { record() } catch (_: LinkageError) { } catch (_: Exception) { }
    }
    try { cleanup() }
    catch (_: LinkageError) { failed() }
    catch (_: Exception) { failed() }
}
