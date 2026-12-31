package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.ConnectionSampleToken
import com.github.kr328.clash.core.model.ConnectionScope
import java.util.UUID
import kotlinx.serialization.json.JsonObject

/**
 * Optional service-local observation request. The service must already
 * possess an authorized current profile/owner/clear-epoch storage lease and
 * have passed the volatile or durable admission gate for this exact
 * ordinary foreground rank read. This is not a direct controller API.
 *
 * The original controller document never crosses the core boundary; only
 * the window's bounded aggregate pendingBatch and durable confirm receipt
 * are exposed. The service supplies a strict catalog/PSL site projection,
 * approved exact profile-leaf label verifier, verified OS app owner and
 * real capture clocks (elapsedRealtimeNanos + current wall time).
 *
 * No timer, storage write, additional request, or native ledger is enabled
 * here. The host must independently recheck the same lease before writing
 * and confirm only on actual durable APPLIED/ALREADY_APPLIED readback.
 */
class RustTrafficCaptureRequest(
    private val window: RustTrafficDeltaWindow,
    private val currentScope: () -> ConnectionScope?,
    private val currentDataEpoch: () -> UUID?,
    private val captureClock: () -> CaptureClock,
    private val verifyApplication: (String, Int?) -> Boolean,
    private val siteForDomain: (String) -> String?,
    private val verifyNode: (String) -> Boolean,
    private val ensureActive: () -> Unit,
    private val bufferOnly: Boolean = false,
) {
    data class CaptureClock(val wallMillis: Long, val elapsedNanos: Long)

    internal class Receipt(val token: ConnectionSampleToken, val wallMillis: Long)

    private fun current(): Boolean =
        currentScope() == window.scope && currentDataEpoch() == window.dataEpoch

    /** Captured once, immediately after the existing bounded HTTP read. */
    internal fun receipt(profileId: String, generation: Long): Receipt? {
        ensureActive()
        if (window.scope.profileId.toString() != profileId || window.scope.generation != generation ||
            !current() || window.pendingBatch(window.scope, window.dataEpoch) != null) return null
        val stamp = captureClock()
        if (stamp.wallMillis < 0L || stamp.elapsedNanos < 0L) return null
        return Receipt(ConnectionSampleToken(window.scope, UUID.randomUUID(), stamp.elapsedNanos), stamp.wallMillis)
    }

    /** Only called after the ordinary rank parser/reducer accepted the exact
     * same document. A stale scope is rejected before decoding; do not call
     * the storage/owner verifier per row. Its actual outer CAS is mandatory. */
    internal fun observe(document: JsonObject, receipt: Receipt, checkpoint: () -> Unit) {
        ensureActive()
        checkpoint()
        if (!current() || receipt.token.scope != window.scope) return
        fun check() {
            // Cancellation and authenticated endpoint checks per row.
            // The service's profile/epoch authority may involve storage or
            // locks, so check it before and after the bounded projection,
            // not thousands of times in the loop.
            ensureActive()
            checkpoint()
        }
        val prepared = window.prepare(receipt.token, window.scope, window.dataEpoch, receipt.wallMillis, document,
            verifyApplication, siteForDomain, verifyNode, ::check, bufferOnly)
        try {
            ensureActive()
            checkpoint()
            if (!current()) controlError("history_scope_changed")
        } catch (failure: Exception) {
            // Single-flight owner has not received this new batch; there
            // is no durable write to reconcile yet. Never discard an older
            // published pending batch awaiting its real storage receipt.
            if (prepared != null) window.discardUnpublished(prepared)
            throw failure
        }
    }
}
