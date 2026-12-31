package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.core.rust.RustTrafficCaptureRequest
import com.github.kr328.clash.core.rust.RustTrafficDeltaWindow
import java.util.UUID

/**
 * Process-local Rust aggregate source. The coordinator is the only admission,
 * epoch and durable commit authority. Use [shared] with its single foreground
 * poll; this adapter does not query the engine, storage, profile or schedule.
 *
 * A successful permit binds one existing runtime observation, and subsequent
 * captures retain the source window only for the exact same authority lease.
 * A replaced lease starts a fresh baseline at the authority's next sequence.
 * The original tracker response/IDs never leave core.
 */
internal class RustTrafficHistorySource {
    companion object {
        val shared = RustTrafficHistorySource()
    }

    internal class Capture internal constructor(
        val permit: TrafficHistoryCoordinator.Permit,
        val request: RustTrafficCaptureRequest,
    ) {
        override fun toString() = "RustTrafficHistorySource.Capture(<redacted>)"
    }

    private class State(
        val lease: TrafficHistoryLease,
        val window: RustTrafficDeltaWindow,
        var nextSequence: Long,
    ) {
        var active: Capture? = null
        var receipt: TrafficHistoryCoordinator.SourceReceipt? = null
    }
    private var state: State? = null
    private var retired: TrafficHistoryCoordinator.Permit? = null

    /** Called only after the coordinator's existing foreground/cadence gate.
     * Independently check the actual permit scope and epoch **outside** the
     * source lock: a durable commit can call its pure confirm while holding
     * the coordinator/profile lock, so do not invert that locking order.
     * The callback authorities recheck before/after actual controller read. */
    fun begin(
        permit: TrafficHistoryCoordinator.Permit,
        currentScope: () -> ConnectionScope?,
        currentDataEpoch: () -> UUID?,
        clock: () -> RustTrafficCaptureRequest.CaptureClock,
        verifyApplication: (String, Int?) -> Boolean,
        strictSiteForDomain: (String) -> String?,
        verifyExactLeaf: (String) -> Boolean,
        ensureActive: () -> Unit,
    ): Capture? {
        ensureActive()
        val lease = permit.lease
        if (lease.scope.engine != ConnectionEngine.RUST || permit.sequence <= 0 ||
            permit.sequence < lease.nextSequence || currentScope() != lease.scope ||
            currentDataEpoch() != lease.dataEpoch) return null
        ensureActive()
        return synchronized(this) {
            if (retired === permit) return@synchronized null
            val old = state
            val s = if (old?.lease === lease) old else {
                // A trusted new permit belongs to a different lease; never
                // re-use previous marks or stale pending bytes across leases.
                val window = try {
                    RustTrafficDeltaWindow(lease.scope, lease.dataEpoch, lease.zoneId, permit.sequence)
                } catch (_: IllegalArgumentException) {
                    return@synchronized null // invalid calendar/sequence is not a capture
                }
                State(lease, window, permit.sequence).also { state = it }
            }
            if (s.active != null || s.nextSequence != permit.sequence) return@synchronized null
            val request = RustTrafficCaptureRequest(
                s.window, currentScope, currentDataEpoch, clock, verifyApplication,
                strictSiteForDomain, verifyExactLeaf, ensureActive, bufferOnly = permit.bufferOnly,
            )
            Capture(permit, request).also { s.active = it; retired = null }
        }
    }

    /** Invoked under the coordinator lock after checking the exact permit. */
    @Synchronized fun acceptObservation(capture: Capture): Boolean {
        val s = state ?: return false
        val p = capture.permit
        if (!p.bufferOnly || s.active !== capture || s.lease !== p.lease ||
            s.nextSequence != p.sequence || s.receipt != null) return false
        if (!s.window.acceptObservation(p.lease.scope, p.lease.dataEpoch, p.sequence, p.issuedElapsedMs)) return false
        s.active = null
        retired = p
        return true
    }

    /** Call after the existing single raw-response rank read, with current
     * scope/epoch independently measured again. No positive delta is invented
     * on fallback or empty capture; a real baseline batch may have zero rows.
     * Returning the same pending SourceReceipt never resamples the engine. */
    @Synchronized
    fun receipt(
        capture: Capture,
        actualScope: ConnectionScope?,
        actualDataEpoch: UUID?,
    ): TrafficHistoryCoordinator.SourceReceipt? {
        val s = state ?: return null
        val permit = capture.permit
        val lease = s.lease
        if (permit.bufferOnly || s.active !== capture || permit.lease !== lease ||
            actualScope != lease.scope || actualDataEpoch != lease.dataEpoch ||
            s.nextSequence != permit.sequence) return null
        s.receipt?.let { return it }
        val sampled = s.window.pendingBatch(actualScope, lease.dataEpoch) ?: return null
        if (sampled.scope != lease.scope || sampled.dataEpoch != lease.dataEpoch ||
            sampled.sequence != permit.sequence || sampled.zoneId != lease.zoneId ||
            sampled.elapsedNanos < 0 || sampled.elapsedNanos / 1_000_000L < permit.issuedElapsedMs ||
            sampled.entries.size > TrafficHistoryStore.MAX_BATCH_ROWS ||
            sampled.priorEntries.size > TrafficHistoryStore.MAX_BATCH_ROWS) return null
        // Lossless transfer of already verified, bounded aggregate rows.
        // Never trim, relabel, reinterpret a host or transform an unknown into
        // a named row. The durable store independently checks all totals and
        // canonical labels again, then verifies the exact on-disk digest.
        fun project(rows: List<RustTrafficDeltaWindow.Delta>) = rows.map { row ->
            val dimension = when (row.dimension) {
                RustTrafficDeltaWindow.Dimension.APPLICATION -> TrafficHistoryDimension.APPLICATION
                RustTrafficDeltaWindow.Dimension.WEBSITE -> TrafficHistoryDimension.WEBSITE
                RustTrafficDeltaWindow.Dimension.NODE -> TrafficHistoryDimension.NODE
            }
            TrafficHistoryDelta(dimension, row.label, row.upload, row.download)
        }
        val batch = TrafficHistoryBatch(
            sampled.scope, sampled.dataEpoch, sampled.sequence, sampled.capturedAtMillis,
            sampled.elapsedNanos, sampled.zoneId, project(sampled.entries),
            sampled.priorCapturedAtMillis, project(sampled.priorEntries),
        )
        val result = TrafficHistoryCoordinator.SourceReceipt(batch) { confirmedScope, confirmedEpoch, confirmedSequence ->
            // Invoked solely by authority after APPLIED/ALREADY_APPLIED durable
            // readback under the same lock. Pure, no I/O or owner callbacks.
            synchronized(this) {
                if (state !== s || s.active !== capture || s.lease !== permit.lease ||
                    confirmedScope != batch.scope || confirmedEpoch != batch.dataEpoch ||
                    confirmedSequence != batch.sequence || s.nextSequence != confirmedSequence) {
                    false
                } else if (!s.window.confirm(sampled, confirmedScope, confirmedEpoch, confirmedSequence)) {
                    false
                } else {
                    s.active = null
                    s.receipt = null
                    if (confirmedSequence == Long.MAX_VALUE) {
                        state = null
                        retired = permit
                    } else s.nextSequence = confirmedSequence + 1L
                    true
                }
            }
        }
        s.receipt = result
        return result
    }

    /** Revoke only the exact failed/retired capture after authority cancel;
     * an uncertain commit's exact bounded receipt must instead be retained
     * on RETRY_EXACT until the coordinator settles or retires it. */
    @Synchronized fun retire(capture: Capture) {
        if (state?.active === capture) {
            state = null
            retired = capture.permit
        }
    }

    /** Owner calls after the coordinator revokes view/teardown/clear. */
    @Synchronized fun retireAll() {
        retired = state?.active?.permit ?: retired
        state = null
    }
}
