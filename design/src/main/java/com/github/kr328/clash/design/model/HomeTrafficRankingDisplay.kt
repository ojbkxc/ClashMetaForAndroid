package com.github.kr328.clash.design.model

import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import kotlin.math.roundToInt

/** Pure presentation helpers. Counts are never invented or accumulated across samples. */
object HomeTrafficRankingDisplay {
    const val collapsedRows = 5
    const val maxRows = ActiveTrafficRanking.MAX_RANK

    // Counter values are observations, not estimates. Check each direction
    // independently (their sum could overflow Long).
    private fun isPositive(row: ActiveTrafficRankRow): Boolean =
        row.upload >= 0L && row.download >= 0L && (row.upload > 0L || row.download > 0L)

    fun positiveRows(rows: List<ActiveTrafficRankRow>): List<ActiveTrafficRankRow> =
        rows.filter(::isPositive).take(maxRows)

    fun visibleSnapshot(snapshot: ActiveTrafficRanking?): ActiveTrafficRanking? =
        snapshot?.takeIf {
            it.applications.any(::isPositive) || it.websites.any(::isPositive) || it.nodes.any(::isPositive)
        }

    /** Navigation is available only from a real positive ranking for this profile. */
    fun canOpenConnections(snapshot: ActiveTrafficRanking?, profileId: String?, visible: Boolean): Boolean =
        visible && profileId != null && visibleSnapshot(snapshot)?.profileId == profileId

    fun visibleCount(available: Int, expanded: Boolean): Int =
        available.coerceIn(0, if (expanded) maxRows else collapsedRows)

    fun safeName(raw: String): String = raw.take(128)
        .filter { !it.isISOControl() && it !in '\u202a'..'\u202e' &&
            it !in '\u2066'..'\u2069' }.trim()

    /** Relative to the largest row, not a claimed fraction of overall usage. */
    fun progress(upload: Long, download: Long, topUpload: Long, topDownload: Long): Int {
        if (listOf(upload, download, topUpload, topDownload).any { it < 0L }) return 0
        val largest = topUpload.toDouble() + topDownload.toDouble()
        if (largest <= 0.0) return 0
        val total = upload.toDouble() + download.toDouble()
        if (total <= 0.0) return 0
        return ((total / largest).coerceIn(0.0, 1.0) * 1000).roundToInt().coerceAtLeast(20)
    }
}
