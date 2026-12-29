package com.github.kr328.clash

import java.util.concurrent.atomic.AtomicBoolean

/** A boot/update delivery requests at most one restoration in this process.
 * Manual VPN starts remain independent. An accepted request is not readiness. */
internal class BootRestoreGate {
    private val attempted = AtomicBoolean(false)

    suspend fun tryRestore(
        supportedAction: Boolean,
        eligible: () -> Boolean,
        profileAvailable: suspend () -> Boolean,
        requestAuthorizedStart: suspend () -> Boolean,
    ): Boolean {
        if (!supportedAction || !eligible() || !attempted.compareAndSet(false, true)) return false
        if (!profileAvailable() || !eligible()) return false
        return requestAuthorizedStart()
    }
}
