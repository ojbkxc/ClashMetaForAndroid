package com.github.kr328.clash.design.model

import java.util.UUID

/** Screen-local feedback, not a new source of truth for the profile worker.
 * Receipts have a profile UUID but no request ID; keep only one pending marker
 * per profile, and stop claiming any pending work when observation is lost. */
class ProfilePageState {
    var dispatchingAll = false
    private val requested = mutableMapOf<UUID, Long>()
    val allUpdating: Boolean get() = dispatchingAll || requested.isNotEmpty()

    fun isRequested(uuid: UUID): Boolean = requested.containsKey(uuid)

    fun request(uuid: UUID, nowElapsed: Long): Boolean {
        if (uuid in requested) return false
        requested[uuid] = nowElapsed
        return true
    }

    fun settle(uuid: UUID): Boolean = requested.remove(uuid) != null

    fun retainExisting(uuids: Set<UUID>): Set<UUID> {
        val removed = requested.keys.filterNot { it in uuids }.toSet()
        removed.forEach(requested::remove)
        return removed
    }

    // A worker can finish when this screen isn't observing. Remove stale visual
    // feedback without claiming a timeout or cancelling any real update.
    fun expire(nowElapsed: Long): Set<UUID> {
        val removed = requested.filterValues { nowElapsed < it || nowElapsed - it >= 180_000L }.keys
        removed.forEach(requested::remove)
        return removed
    }

    fun clear(): Set<UUID> {
        dispatchingAll = false
        return requested.keys.toSet().also { requested.clear() }
    }
}
