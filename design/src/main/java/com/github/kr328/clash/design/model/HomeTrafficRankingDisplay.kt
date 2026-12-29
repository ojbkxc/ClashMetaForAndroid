package com.github.kr328.clash.design.model

import kotlin.math.roundToInt

/** Pure presentation helpers. Counts are never invented or accumulated across samples. */
object HomeTrafficRankingDisplay {
    const val collapsedRows = 3
    const val maxRows = 20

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
        return ((total / largest).coerceIn(0.0, 1.0) * 1000).roundToInt()
    }
}
