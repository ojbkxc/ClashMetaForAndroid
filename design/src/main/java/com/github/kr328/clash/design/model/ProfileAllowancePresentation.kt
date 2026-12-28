package com.github.kr328.clash.design.model

/** A subscription-list view of the same byte allowance shown on the home screen. */
data class ProfileAllowancePresentation(
    val used: Long,
    val total: Long,
    val progress: Int,
) {
    enum class Tone { Normal, Warning, Critical }

    val underOnePercent: Boolean get() = used > 0L && progress < 10
    val percent: Int get() = progress / 10
    val tone: Tone
        get() = when {
            progress >= 850 -> Tone.Critical
            progress >= 600 -> Tone.Warning
            else -> Tone.Normal
        }

    companion object {
        fun from(upload: Long, download: Long, total: Long): ProfileAllowancePresentation? {
            // The profile list has always hidden absent/non-meaningful allowance metadata.
            if (total < 2L) return null
            val up = upload.coerceAtLeast(0L)
            val used = up + download.coerceIn(0L, Long.MAX_VALUE - up)
            val progress = ((used.toDouble() / total) * 1000).toInt().coerceIn(0, 1000)
            return ProfileAllowancePresentation(used, total, progress)
        }
    }
}
