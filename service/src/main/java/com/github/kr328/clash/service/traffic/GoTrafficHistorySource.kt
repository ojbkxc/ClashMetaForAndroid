package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.core.GoTrafficCaptureRequest
import com.github.kr328.clash.core.GoTrafficDeltaWindow
import java.util.UUID

/**
 * Process-local Go aggregate source. The coordinator is the only admission,
 * epoch and durable commit authority. Use [shared] with its single foreground
 * poll; this adapter does not query the engine, storage, profile or schedule.
 *
 * A successful permit binds one existing runtime observation, and subsequent
 * captures retain the source window only for the exact same authority lease.
 * A replaced lease starts a fresh baseline at the authority's next sequence.
 * The original tracker response/IDs never leave core.
 */
internal class GoTrafficHistorySource {
    companion object {
        val shared = GoTrafficHistorySource()
    }

    internal class Capture internal constructor(
        val permit: TrafficHistoryCoordinator.Permit,
        val request: GoTrafficCaptureRequest,
    ) {
        override fun toString() = "GoTrafficHistorySource.Capture(<redacted>)"
    }

    private class State(
        val lease: TrafficHistoryLease,
        val window: GoTrafficDeltaWindow,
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
        clock: () -> GoTrafficCaptureRequest.CaptureClock,
        verifyApplication: (String, Int?) -> Boolean,
        strictSiteForDomain: (String) -> String?,
        verifyExactLeaf: (String) -> Boolean,
        ensureActive: () -> Unit,
    ): Capture? {
        ensureActive()
        val lease = permit.lease
        if (lease.scope.engine != ConnectionEngine.GO || permit.sequence <= 0 ||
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
                    GoTrafficDeltaWindow(lease.scope, lease.dataEpoch, lease.zoneId, permit.sequence)
                } catch (_: IllegalArgumentException) {
                    return@synchronized null // invalid calendar/sequence is not a capture
                }
                State(lease, window, permit.sequence).also { state = it }
            }
            if (s.active != null || s.nextSequence != permit.sequence) return@synchronized null
            val request = GoTrafficCaptureRequest(
                s.window, currentScope, currentDataEpoch, clock, verifyApplication,
                { host -> strictSiteForDomain(host)?.takeIf { label ->
                    TrafficHistoryStore.durableLabelOk(ConnectionEngine.GO, TrafficHistoryDimension.WEBSITE, label)
                } }, verifyExactLeaf, ensureActive,
            )
            Capture(permit, request).also { s.active = it; retired = null }
        }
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
        if (s.active !== capture || permit.lease !== lease ||
            actualScope != lease.scope || actualDataEpoch != lease.dataEpoch ||
            s.nextSequence != permit.sequence) return null
        s.receipt?.let { return it }
        val sampled = s.window.pendingBatch(actualScope, lease.dataEpoch) ?: return null
        if (sampled.scope != lease.scope || sampled.dataEpoch != lease.dataEpoch ||
            sampled.sequence != permit.sequence || sampled.zoneId != lease.zoneId ||
            sampled.elapsedNanos < 0 || sampled.elapsedNanos / 1_000_000L < permit.issuedElapsedMs ||
            sampled.entries.size > TrafficHistoryStore.MAX_BATCH_ROWS) return null
        // Lossless transfer of already verified, bounded aggregate rows.
        // Never trim, relabel, reinterpret a host or transform an unknown into
        // a named row. The durable store independently checks all totals and
        // canonical labels again, then verifies the exact on-disk digest.
        val batch = TrafficHistoryBatch(
            sampled.scope, sampled.dataEpoch, sampled.sequence, sampled.capturedAtMillis,
            sampled.elapsedNanos, sampled.zoneId, sampled.entries.map { row ->
                val dimension = when (row.dimension) {
                    GoTrafficDeltaWindow.Dimension.APPLICATION -> TrafficHistoryDimension.APPLICATION
                    GoTrafficDeltaWindow.Dimension.WEBSITE -> TrafficHistoryDimension.WEBSITE
                    GoTrafficDeltaWindow.Dimension.NODE -> TrafficHistoryDimension.NODE
                }
                if (!TrafficHistoryStore.durableLabelOk(ConnectionEngine.GO, dimension, row.label)) return null
                TrafficHistoryDelta(dimension, row.label, row.upload, row.download)
            },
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
