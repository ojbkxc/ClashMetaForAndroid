package com.github.kr328.clash

import com.github.kr328.clash.service.RUST_HOME_TRAFFIC_UNAVAILABLE

/** UI-only lifetime of the existing ready-status identity. The private
 * manager still verifies the actual runtime scope before and after reading. */
internal class RustHomeTrafficReadGate<T : Any> {
    class Ticket<T : Any> internal constructor(
        val profileId: String, val epoch: Long, val generation: Long, val owner: T,
    )
    class Reconcile<T : Any> internal constructor(val profileId: String, val epoch: Long, val owner: T)

    // A verified imported-profile target may outlive a transient missing
    // ready response, but must never outlive the UI/profile epoch.
    private data class Target(val profileId: String, val epoch: Long)
    private var target: Target? = null
    private var current: Ticket<T>? = null
    private var reconciling: Reconcile<T>? = null
    private var lastAttempt: Long? = null

    companion object {
        const val RECONCILE_BACKOFF_MS = 3000L
    }

    /** Whether a prior displayed meter must be cleared. */
    fun confirm(profileId: String?, epoch: Long, generation: Long?, owner: T?): Boolean {
        val next = profileId?.takeIf { it.isNotEmpty() }?.let { Target(it, epoch) }
        val old = current
        if (target != next) {
            target = next
            current = null
            lastAttempt = null
        }
        // Any explicitly refreshed status supersedes a pending older read.
        reconciling = null
        if (next == null || generation == null || generation <= 0L || owner == null) {
            current = null
            return old != null
        }
        if (current != null && old != null && old.profileId == next.profileId && old.epoch == epoch &&
            old.generation == generation && old.owner === owner) return false
        current = Ticket(next.profileId, epoch, generation, owner)
        return true
    }

    fun begin(profileId: String?, epoch: Long, owner: T?): Ticket<T>? =
        current?.takeIf { it.profileId == profileId && it.epoch == epoch && it.owner === owner }

    fun accepts(ticket: Ticket<T>, profileId: String?, epoch: Long, owner: T?): Boolean =
        current === ticket && begin(profileId, epoch, owner) === ticket

    /** Unavailable is not a measured 0/0: retire only this exact sample's
     * readiness stamp, leaving the confirmed imported target for recovery. */
    fun retire(ticket: Ticket<T>) {
        if (current === ticket) current = null
    }

    /** One attempt on the existing foreground ticker, only if unconfirmed
     * or the binding was replaced. No periodic work for a valid zero sample. */
    fun beginReconcile(profileId: String?, epoch: Long, owner: T?, elapsed: Long): Reconcile<T>? {
        val wanted = target ?: return null
        if (wanted.profileId != profileId || wanted.epoch != epoch ||
            begin(profileId, epoch, owner) != null) return null
        // Once the bound owner mismatches, its old receipt is retired even
        // if no replacement is available or retry is still in backoff.
        current = null
        if (owner == null || elapsed < 0L || reconciling != null) return null
        val last = lastAttempt
        if (last != null && (elapsed < last || elapsed - last < RECONCILE_BACKOFF_MS)) return null
        lastAttempt = elapsed
        return Reconcile(wanted.profileId, epoch, owner).also { reconciling = it }
    }

    fun finishReconcile(attempt: Reconcile<T>, profileId: String?, epoch: Long,
                        owner: T?, generation: Long?): Boolean {
        if (reconciling !== attempt) return false
        reconciling = null
        if (target != Target(attempt.profileId, attempt.epoch) || profileId != attempt.profileId ||
            epoch != attempt.epoch || owner !== attempt.owner || generation == null || generation <= 0L)
            return false
        current = Ticket(attempt.profileId, epoch, generation, attempt.owner)
        return true
    }

    fun available(packed: Long?): Boolean = packed != null && packed != RUST_HOME_TRAFFIC_UNAVAILABLE
    fun display(packed: Long?): Long? = packed?.takeIf { available(it) && it != 0L }
}
