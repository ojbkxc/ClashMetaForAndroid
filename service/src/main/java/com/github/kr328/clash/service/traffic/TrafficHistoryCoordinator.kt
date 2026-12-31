package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import java.util.UUID

/** One service process coordinator. This type never starts an engine, calls
 * network/native code, or schedules work. All paths are bounded and are called
 * by an explicitly foreground ranking view; native sampling runs outside its lock.
 */
internal class TrafficHistoryCoordinator(private val store: TrafficHistoryStore) {
    companion object {
        const val VIEW_LEASE_MS = 45_000L
        private const val CAPTURE_LEASE_MS = 30_000L
    }

    internal class Permit internal constructor(
        val view: UUID, val lease: TrafficHistoryLease, val sequence: Long,
        internal val issuedElapsedMs: Long,
        val bufferOnly: Boolean = false,
    ) {
        override fun toString() = "TrafficHistoryCoordinator.Permit(<redacted>)"
    }

    /** This tiny token proves a current foreground view was renewed, even when
     * capture cadence or unsupported storage deliberately yields no permit.
     * It is private to the service; only its validated boolean is returned. */
    internal class Renewal internal constructor(
        val view: UUID, val scope: ConnectionScope,
    ) {
        override fun toString() = "TrafficHistoryCoordinator.Renewal(<redacted>)"
    }
    internal class Admission internal constructor(val permit: Permit?, val renewal: Renewal?)

    /** Internal receipt holds only already aggregated deltas. The confirm callback
     * advances the exact source window's in-memory baseline and must not perform
     * I/O, read a profile lock, query a controller, or retry a native action. */
    internal class SourceReceipt(
        val batch: TrafficHistoryBatch,
        val confirm: (ConnectionScope, UUID, Long) -> Boolean,
    ) {
        override fun toString() = "TrafficHistoryCoordinator.SourceReceipt(<redacted>)"
    }

    internal enum class Outcome { CONFIRMED, DURABLE_SOURCE_RETIRED, RETRY_EXACT, RETIRED, STALE }

    private class View(val id: UUID, val selected: TrafficHistoryScope, var expires: Long, var lastElapsedMs: Long) {
        var lease: TrafficHistoryLease? = null
        var nextSequence = 0L
        var permit: Permit? = null
        var observationAt: Long? = null
        var pending: SourceReceipt? = null
        var renewal: Renewal? = null
    }
    private var view: View? = null

    private fun deadline(now: Long): Long =
        if (now > Long.MAX_VALUE - VIEW_LEASE_MS) Long.MAX_VALUE else now + VIEW_LEASE_MS

    private fun reset(v: View) {
        v.lease?.let(store::retire)
        v.lease = null; v.nextSequence = 0L; v.permit = null; v.pending = null
        v.observationAt = null
    }

    /** Selection is independently confirmed by the Android facade; not a UUID
     * taken on trust from UI. Opening a different view revokes previous work. */
    @Synchronized
    fun open(id: UUID, selected: TrafficHistoryScope, elapsedMs: Long): Boolean {
        if (elapsedMs < 0) return false
        val current = view
        if (current?.id == id && current.selected == selected && elapsedMs in current.lastElapsedMs until current.expires) {
            current.lastElapsedMs = elapsedMs
            current.expires = deadline(elapsedMs)
            return true
        }
        current?.let(::reset)
        view = View(id, selected, deadline(elapsedMs), elapsedMs)
        return true
    }

    @Synchronized fun close(id: UUID) {
        view?.takeIf { it.id == id }?.let { reset(it); view = null }
    }

    @Synchronized fun closeAll() {
        view?.let(::reset); view = null
    }

    private fun current(id: UUID, selected: TrafficHistoryScope?, elapsedMs: Long): View? {
        val v = view?.takeIf { it.id == id } ?: return null
        if (elapsedMs < v.lastElapsedMs || elapsedMs >= v.expires || selected != v.selected) {
            reset(v); view = null; return null
        }
        v.lastElapsedMs = elapsedMs
        return v
    }

    private fun matches(v: View, ready: ConnectionScope?): Boolean =
        ready != null && ready.engine == v.selected.engine && ready.profileId == v.selected.profileId

    /** Existing fixture/source entrypoint: retain the permit-only contract. */
    fun preflight(
        id: UUID, selected: TrafficHistoryScope?, ready: ConnectionScope?, zone: String,
        wallMs: Long, elapsedMs: Long, elapsedNanos: Long,
    ): Permit? = preflightWithRenewal(id, selected, ready, zone, wallMs, elapsedMs, elapsedNanos).permit

    /** Called by existing foreground rank poll before its actual native read.
     * A 30s cadence check uses no disk, and any pending uncertain commit must
     * be settled under the exact same permit before a new native capture.
     * Renewal is not inferred from a successful ordinary rank response. */
    @Synchronized
    fun preflightWithRenewal(
        id: UUID, selected: TrafficHistoryScope?, ready: ConnectionScope?, zone: String,
        wallMs: Long, elapsedMs: Long, elapsedNanos: Long,
        allowRustBuffer: Boolean = false,
    ): Admission {
        val v = current(id, selected, elapsedMs) ?: return Admission(null, null)
        if (!matches(v, ready) || ready == null) {
            reset(v); v.renewal = null; return Admission(null, null)
        }
        v.expires = deadline(elapsedMs)
        val renewed = Renewal(v.id, ready).also { v.renewal = it }
        if (v.lease?.scope != ready || v.lease?.zoneId != zone) {
            reset(v)
            val activated = store.activate(ready, zone, wallMs) ?: return Admission(null, renewed)
            v.lease = activated
            v.nextSequence = activated.nextSequence
        }
        val lease = v.lease ?: return Admission(null, renewed)
        val existing = v.permit
        if (existing != null) {
            if (elapsedMs < existing.issuedElapsedMs || elapsedMs - existing.issuedElapsedMs > CAPTURE_LEASE_MS) reset(v)
            return Admission(null, renewed)
        }
        val bufferOnly = !store.canCapture(lease, wallMs, elapsedNanos)
        if (bufferOnly && (!allowRustBuffer || ready.engine != ConnectionEngine.RUST ||
                !store.canObserve(lease, wallMs, elapsedNanos) ||
                v.observationAt?.let { elapsedMs - it < 3_000L } == true)) return Admission(null, renewed)
        val permit = Permit(v.id, lease, v.nextSequence, elapsedMs, bufferOnly)
        v.observationAt = elapsedMs
        v.permit = permit
        return Admission(permit, renewed)
    }

    /** Read-only post-response validation; never renews the deadline itself. */
    @Synchronized
    fun renewalCurrent(renewal: Renewal, selected: TrafficHistoryScope?, ready: ConnectionScope?,
                       elapsedMs: Long): Boolean {
        val v = current(renewal.view, selected, elapsedMs) ?: return false
        return v.renewal === renewal && renewal.scope == ready && matches(v, ready)
    }

    @Synchronized
    fun currentDataEpoch(permit: Permit, selected: TrafficHistoryScope?, ready: ConnectionScope?,
                         elapsedMs: Long): UUID? {
        val v = current(permit.view, selected, elapsedMs) ?: return null
        return permit.lease.dataEpoch.takeIf {
            v.permit === permit && v.lease === permit.lease && permit.lease.scope == ready &&
                elapsedMs >= permit.issuedElapsedMs && elapsedMs - permit.issuedElapsedMs <= CAPTURE_LEASE_MS
        }
    }

    /** Only a foreground view can advance source memory. This path does
     * no storage I/O and must never acknowledge a durable receipt. */
    @Synchronized
    fun finishObservation(
        permit: Permit, selected: TrafficHistoryScope?, ready: ConnectionScope?, elapsedMs: Long,
        accept: () -> Boolean,
    ): Boolean {
        if (!permit.bufferOnly || currentDataEpoch(permit, selected, ready, elapsedMs) == null) return false
        val v = view ?: return false
        if (v.pending != null || v.nextSequence != permit.sequence || !accept()) return false
        v.permit = null
        return true
    }

    @Synchronized fun cancel(permit: Permit) {
        // Only exact owner ticket may cancel, including a suspended capture.
        view?.takeIf { it.permit === permit }?.let(::reset)
    }

    /** Caller holds the real profile selection lock for this short durable
     * operation. readyNow checks readiness generation again after disk I/O.
     * No callbacks occur for retired/foreign tickets. A commit already admitted
     * while ready can become historical data on disconnect; the source is not
     * advanced after loss of readiness. A confirmed clear waits on the same
     * lock, rotates epoch and cannot be resurrected by a later receipt. */
    @Synchronized
    fun complete(
        permit: Permit, selected: TrafficHistoryScope?, ready: ConnectionScope?,
        receipt: SourceReceipt, wallMs: Long, elapsedMs: Long,
        readyNow: () -> ConnectionScope?,
    ): Outcome {
        val v = current(permit.view, selected, elapsedMs) ?: return Outcome.STALE
        if (permit.bufferOnly || v.permit !== permit || v.pending != null) return Outcome.STALE
        return apply(v, permit, ready, receipt, wallMs, elapsedMs, readyNow, first = true)
    }

    /** One exact retry of an uncertain durable append; never a repeated native
     * request, changed batch, or unbounded loop. Then retire/rebaseline. */
    @Synchronized
    fun retry(
        id: UUID, selected: TrafficHistoryScope?, ready: ConnectionScope?,
        wallMs: Long, elapsedMs: Long, readyNow: () -> ConnectionScope?,
    ): Outcome? {
        val v = current(id, selected, elapsedMs) ?: return Outcome.STALE
        val pending = v.pending ?: return null
        val permit = v.permit ?: run { reset(v); return Outcome.RETIRED }
        return apply(v, permit, ready, pending, wallMs, elapsedMs, readyNow, first = false)
    }

    private fun apply(
        v: View, permit: Permit, ready: ConnectionScope?, receipt: SourceReceipt,
        wallMs: Long, elapsedMs: Long, readyNow: () -> ConnectionScope?, first: Boolean,
    ): Outcome {
        val b = receipt.batch
        if (permit.lease !== v.lease || b.scope != ready || b.scope != permit.lease.scope ||
            b.dataEpoch != permit.lease.dataEpoch || b.sequence != permit.sequence ||
            elapsedMs < permit.issuedElapsedMs || elapsedMs - permit.issuedElapsedMs > CAPTURE_LEASE_MS ||
            b.elapsedNanos < 0 || b.elapsedNanos / 1_000_000L !in permit.issuedElapsedMs..elapsedMs ||
            readyNow() != ready) {
            reset(v); return Outcome.STALE
        }
        return when (store.append(permit.lease, b, wallMs)) {
            TrafficHistoryCommit.APPLIED, TrafficHistoryCommit.ALREADY_APPLIED -> {
                val confirmed = if (readyNow() == ready) try {
                    receipt.confirm(b.scope, b.dataEpoch, b.sequence)
                } catch (_: Exception) { false } else false
                if (!confirmed || b.sequence == Long.MAX_VALUE) {
                    reset(v); Outcome.DURABLE_SOURCE_RETIRED
                } else {
                    v.nextSequence = b.sequence + 1
                    v.permit = null; v.pending = null
                    Outcome.CONFIRMED
                }
            }
            TrafficHistoryCommit.UNAVAILABLE -> if (first && readyNow() == ready) {
                v.pending = receipt; Outcome.RETRY_EXACT
            } else { reset(v); Outcome.RETIRED }
            TrafficHistoryCommit.THROTTLED, TrafficHistoryCommit.REJECTED -> {
                reset(v); Outcome.RETIRED
            }
        }
    }

    @Synchronized
    fun readAll(expected: TrafficHistoryScope, selected: TrafficHistoryScope?, wallMs: Long): TrafficHistoryRead =
        if (selected != expected) TrafficHistoryRead.Unavailable else store.readAll(expected, wallMs)

    @Synchronized
    fun clear(expected: TrafficHistoryScope, selected: TrafficHistoryScope?, epoch: UUID,
              revision: Long, wallMs: Long): TrafficHistoryClearResult {
        if (selected != expected) return TrafficHistoryClearResult.Stale
        val result = store.clear(expected, epoch, revision, wallMs)
        if (result != TrafficHistoryClearResult.Stale) view?.takeIf { it.selected == expected }?.let(::reset)
        return result
    }
    @Synchronized fun deleteProfile(profileId: UUID): Boolean {
        view?.takeIf { it.selected.profileId == profileId }?.let { reset(it); view = null }
        return store.deleteProfile(profileId)
    }

}
