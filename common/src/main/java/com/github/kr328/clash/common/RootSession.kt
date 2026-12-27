package com.github.kr328.clash.common

import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Owns a process-local session, not a cached decision about the device's grant policy. */
internal class RootSession<S : Any>(
    private val open: () -> S,
    private val liveRoot: (S) -> Boolean,
    private val verifyUid: (S) -> Pair<Int, String>,
    private val close: (S) -> Unit,
) {
    private val authorized = AtomicReference<S?>()
    private val requesting = AtomicBoolean()

    // Never calls open(). A dead or non-root session is forgotten, not replaced.
    fun current(): S? {
        val session = authorized.get() ?: return null
        if (isLiveRoot(session)) return session
        invalidate(session)
        return null
    }

    fun authorizeFromUserAction(): Boolean {
        if (current() != null) return true
        if (!requesting.compareAndSet(false, true)) return false
        try {
            if (current() != null) return true
            val candidate = try {
                open()
            } catch (_: Exception) {
                return false
            }
            val verified = try {
                isLiveRoot(candidate) && verifyUid(candidate).let { (exit, uid) ->
                    exit == 0 && uid.trim() == "0" && isLiveRoot(candidate)
                }
            } catch (_: Exception) {
                false
            }
            if (!verified) {
                closeQuietly(candidate)
                return false
            }
            authorized.set(candidate)
            return true
        } finally {
            requesting.set(false)
        }
    }

    fun invalidate(session: S) {
        if (authorized.compareAndSet(session, null)) closeQuietly(session)
    }

    private fun isLiveRoot(session: S) = try {
        liveRoot(session)
    } catch (_: Exception) {
        false
    }

    private fun closeQuietly(session: S) {
        try {
            close(session)
        } catch (_: Exception) {
            // A closed/revoked shell is already unavailable. Never start a replacement here.
        }
    }
}
