package com.github.kr328.clash.core

import com.github.kr328.clash.core.bridge.Bridge
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.core.model.ConnectionScope
import java.util.UUID

/** One authorized foreground request replacing (not supplementing) the
 * ordinary Go ranking read. The owner has already passed its existing
 * cadence gate and acquired the exact durable lease. No raw source or
 * tracker identity escapes this core adapter. */
class GoTrafficCaptureRequest(
    private val window: GoTrafficDeltaWindow,
    private val currentScope: () -> ConnectionScope?,
    private val currentDataEpoch: () -> UUID?,
    private val captureClock: () -> CaptureClock,
    private val verifyApplication: (String, Int?) -> Boolean,
    private val siteForDomain: (String) -> String?,
    private val verifyNode: (String) -> Boolean,
    private val ensureActive: () -> Unit,
) {
    data class CaptureClock(val wallMillis: Long, val elapsedNanos: Long)

    private fun current(): Boolean = currentScope() == window.scope && currentDataEpoch() == window.dataEpoch

    /** Null means unavailable; do not immediately read a second native rank
     * on this capture path. An independently valid ordinary display remains
     * usable when its history part is null or malformed. */
    fun readRanking(profileId: String, generation: Long, verifyDisplayApplication: (String, Int?) -> Boolean): ActiveTrafficRanking? =
        readRankingWith(profileId, generation, verifyDisplayApplication, Bridge::nativeGoRankingHistoryCombined)

    internal fun readRankingWith(
        profileId: String, generation: Long, verifyDisplayApplication: (String, Int?) -> Boolean,
        read: (String, Long) -> String?,
    ): ActiveTrafficRanking? {
        var prepared: GoTrafficDeltaWindow.Batch? = null
        try {
            ensureActive()
            if (window.scope.profileId.toString() != profileId || window.scope.generation != generation ||
                !current() || window.pendingBatch(window.scope, window.dataEpoch) != null) return null
            val raw = read(profileId, generation) ?: return null
            val clock = captureClock()
            ensureActive()
            if (!current()) return null
            val combined = GoTrafficHistoryParser.combined(raw, ensureActive) ?: return null
            val display = ActiveTrafficReducer.reduce(combined.display.toString(), profileId, generation,
                verifyApplication = verifyDisplayApplication)
            ensureActive()
            if (!current()) return null
            if (clock.wallMillis >= 0 && clock.elapsedNanos >= 0 && combined.history != null) {
                // The raw sample is never returned to the owner. Fail history
                // independently; do not falsify or replace valid rank display.
                prepared = try {
                    window.prepare(window.scope, window.dataEpoch, clock.wallMillis, clock.elapsedNanos,
                        combined.history, verifyApplication, siteForDomain, verifyNode, ensureActive)
                } catch (cancelled: java.util.concurrent.CancellationException) { throw cancelled }
                catch (_: Exception) { null }
            }
            ensureActive()
            if (!current()) {
                prepared?.let(window::discardUnpublished)
                return null
            }
            return display
        } catch (cancelled: java.util.concurrent.CancellationException) {
            prepared?.let(window::discardUnpublished)
            throw cancelled
        } catch (_: Exception) {
            prepared?.let(window::discardUnpublished)
            return null
        } catch (_: LinkageError) {
            prepared?.let(window::discardUnpublished)
            return null
        }
    }
}
