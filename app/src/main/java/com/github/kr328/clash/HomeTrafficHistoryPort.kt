package com.github.kr328.clash

import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.service.traffic.TrafficHistoryClearResult
import com.github.kr328.clash.service.traffic.TrafficHistoryRead
import com.github.kr328.clash.service.traffic.TrafficHistoryScope
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive

/** One authenticated private manager action per call. No automatic retries. */
internal interface HomeTrafficHistoryPort {
    suspend fun readAll(expected: TrafficHistoryScope): TrafficHistoryRead
    suspend fun clear(expected: TrafficHistoryScope, expectedEpoch: UUID,
                      expectedRevision: Long): TrafficHistoryClearResult
    suspend fun sampleActiveRanking(expected: TrafficHistoryScope): ActiveTrafficRanking?
    fun retireRanking()
}

/** Narrow already-resolved manager handle; not a second transport or sampler. */
internal interface HistoryBoundManager {
    fun isCurrent(): Boolean
    suspend fun readAll(expected: TrafficHistoryScope): TrafficHistoryRead
    suspend fun clear(expected: TrafficHistoryScope, epoch: UUID, revision: Long): TrafficHistoryClearResult
    suspend fun open(expected: TrafficHistoryScope, viewId: UUID): Boolean
    suspend fun close(viewId: UUID)
    suspend fun sample(expected: TrafficHistoryScope, viewId: UUID?): ActiveTrafficRanking?
}

/**
 * Foreground view nonce gate. MainActivity's existing ranking single-flight
 * owns the sample cadence. A newly resolved manager is used exactly once for
 * open/ordinary fallback or reused for an opened view. A failed history-aware
 * source response never triggers a second ordinary sample in the same poll.
 */
internal class ScopedHomeTrafficHistoryPort(
    private val resolve: suspend () -> HistoryBoundManager?,
    private val closeOwner: (HistoryBoundManager, UUID) -> Unit,
    private val elapsedMillis: () -> Long,
) : HomeTrafficHistoryPort {
    // Service view expiry is independent of live ranking availability.
    // Only an explicit exact-renewal heartbeat advances this deadline;
    // stale nonce ordinary fallback must eventually reopen.
    private val reopenGapMillis = 40_000L
    private class View(
        val scope: TrafficHistoryScope, val manager: HistoryBoundManager, val id: UUID,
        @Volatile var lastConfirmedAt: Long,
    ) {
        @Volatile var opened = false
        @Volatile var openAttemptFinished = false
        val closeScheduled = AtomicBoolean()
    }

    private val gate = Any()
    private var epoch = 0L
    private var view: View? = null

    private fun epochCurrent(expected: Long): Boolean = synchronized(gate) { epoch == expected }
    private fun current(expected: Long, candidate: View): Boolean =
        synchronized(gate) { epoch == expected && view === candidate } && candidate.manager.isCurrent()

    private fun closeAfterOpen(candidate: View) {
        // If retirement races open, wait for the open attempt to drain in
        // its owner's finally. Closing before open could leave a late nonce
        // behind. No new binder is resolved for a close.
        if (candidate.openAttemptFinished && candidate.closeScheduled.compareAndSet(false, true))
            closeOwner(candidate.manager, candidate.id)
    }

    private fun detach(candidate: View, advance: Boolean) {
        synchronized(gate) {
            if (view === candidate) {
                view = null
                if (advance) epoch++
            }
        }
        closeAfterOpen(candidate)
    }

    override fun retireRanking() {
        val retired = synchronized(gate) { epoch++; view.also { view = null } }
        retired?.let(::closeAfterOpen)
    }

    override suspend fun readAll(expected: TrafficHistoryScope): TrafficHistoryRead {
        val manager = resolve()?.takeIf { it.isCurrent() } ?: return TrafficHistoryRead.Unavailable
        currentCoroutineContext().ensureActive()
        val result = manager.readAll(expected)
        currentCoroutineContext().ensureActive()
        return result.takeIf { manager.isCurrent() } ?: TrafficHistoryRead.Unavailable
    }

    override suspend fun clear(expected: TrafficHistoryScope, expectedEpoch: UUID,
                               expectedRevision: Long): TrafficHistoryClearResult {
        val manager = resolve()?.takeIf { it.isCurrent() } ?: return TrafficHistoryClearResult.Unavailable
        currentCoroutineContext().ensureActive()
        val result = manager.clear(expected, expectedEpoch, expectedRevision)
        currentCoroutineContext().ensureActive()
        return result.takeIf { manager.isCurrent() } ?: TrafficHistoryClearResult.Unavailable
    }

    override suspend fun sampleActiveRanking(expected: TrafficHistoryScope): ActiveTrafficRanking? {
        val now = elapsedMillis()
        if (now < 0) { retireRanking(); return null }
        val old = synchronized(gate) { view }
        if (old != null && (old.scope != expected || !old.manager.isCurrent() ||
                old.openAttemptFinished && old.opened &&
                (now < old.lastConfirmedAt || now - old.lastConfirmedAt >= reopenGapMillis)))
            detach(old, advance = true)
        val (stamp, existing) = synchronized(gate) { epoch to view }
        if (existing != null) {
            if (!existing.opened || !existing.openAttemptFinished || existing.scope != expected) return null
            return sampleOpened(stamp, existing)
        }

        val manager = resolve()?.takeIf { it.isCurrent() } ?: return null
        currentCoroutineContext().ensureActive()
        val openedAt = elapsedMillis()
        if (openedAt < 0) return null
        val candidate = View(expected, manager, UUID.randomUUID(), openedAt)
        synchronized(gate) {
            if (epoch != stamp || view != null || !manager.isCurrent()) return null
            view = candidate
        }

        var keepOpened = false
        try {
            if (!current(stamp, candidate)) return null
            candidate.opened = manager.open(expected, candidate.id)
            candidate.openAttemptFinished = true
            candidate.lastConfirmedAt = elapsedMillis()
            if (candidate.lastConfirmedAt < openedAt) return null
            currentCoroutineContext().ensureActive()
            if (!current(stamp, candidate)) return null
            if (candidate.opened) {
                val snapshot = sampleOpened(stamp, candidate)
                keepOpened = current(stamp, candidate)
                return snapshot
            }

            // Refused/open-unavailable means the history source did not
            // attempt a sample. Ordinary ranking on this exact manager is
            // the only possible data-plane call in this poll.
            detach(candidate, advance = false)
            if (!epochCurrent(stamp) || !manager.isCurrent()) return null
            val snapshot = manager.sample(expected, null)
            currentCoroutineContext().ensureActive()
            return snapshot?.takeIf {
                epochCurrent(stamp) && manager.isCurrent() && it.profileId == expected.profileId.toString()
            }
        } finally {
            candidate.openAttemptFinished = true
            if (!keepOpened || !current(stamp, candidate)) detach(candidate, advance = false)
        }
    }

    private suspend fun sampleOpened(stamp: Long, candidate: View): ActiveTrafficRanking? {
        var keep = false
        try {
            if (!current(stamp, candidate)) return null
            currentCoroutineContext().ensureActive()
            val snapshot = candidate.manager.sample(candidate.scope, candidate.id)
            currentCoroutineContext().ensureActive()
            if (!current(stamp, candidate) ||
                (snapshot != null && snapshot.profileId != candidate.scope.profileId.toString())) return null
            val now = elapsedMillis()
            if (now < candidate.lastConfirmedAt) return null
            if (snapshot?.historyViewRenewed == true) candidate.lastConfirmedAt = now
            keep = true // a bounded read returning null is not proof the view was retired
            return snapshot
        } finally {
            if (!keep) detach(candidate, advance = true)
        }
    }
}
