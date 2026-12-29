package com.github.kr328.clash.core.util

import com.github.kr328.clash.core.model.Traffic
import java.util.Locale

// Match bridge_helper.c: tag 0 is bytes; tags 1..3 are hundredths of KiB/MiB/GiB.
// Determine units only after decoding. A raw byte reading has no x100 scale.
private fun unpack(word: Long): Long {
    val tag = (word ushr 30 and 3).toInt()
    val payload = word and 0x3FFFFFFFL
    return if (tag == 0) payload else (payload shl (10 * tag)) / 100
}

private fun formatTraffic(bytes: Long, decimals: Int): String {
    val (divisor, unit) = when {
        bytes >= 1L.shl(30) -> 1L.shl(30) to "GiB"
        bytes >= 1L.shl(20) -> 1L.shl(20) to "MiB"
        bytes >= 1L.shl(10) -> 1L.shl(10) to "KiB"
        else -> return "$bytes B"
    }
    return String.format(Locale.getDefault(), "%.${decimals}f %s", bytes.toDouble() / divisor, unit)
}

// Presentation consumers compare decoded units, never the tagged packed Long.
fun Traffic.trafficBytePair(): Pair<Long, Long> = unpack(this ushr 32) to unpack(this)

fun Traffic.trafficUpload(): String = formatTraffic(unpack(this ushr 32), 2)
fun Traffic.trafficDownload(): String = formatTraffic(unpack(this), 2)
fun Traffic.trafficTotal(): String = formatTraffic(unpack(this ushr 32) + unpack(this), 2)
fun Traffic.trafficCompactUpload(): String = "↑" + formatTraffic(unpack(this ushr 32), 1)
fun Traffic.trafficCompactDownload(): String = "↓" + formatTraffic(unpack(this), 1)
fun Traffic.trafficCompact(): String = "${trafficCompactUpload()} ${trafficCompactDownload()}"
