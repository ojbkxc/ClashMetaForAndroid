package com.github.kr328.clash.design.model

import java.text.NumberFormat
import java.util.Locale

/** Binary units match the actual byte counter. Omit redundant trailing zeroes. */
object HomeAllowanceFormat {
    fun bytes(value: Long, locale: Locale = Locale.getDefault()): String {
        val bytes = value.coerceAtLeast(0L)
        val (divisor, unit, digits) = when {
            bytes >= 1L.shl(40) -> Triple(1L.shl(40), "TiB", 2)
            bytes >= 1L.shl(30) -> Triple(1L.shl(30), "GiB", 2)
            bytes >= 1L.shl(20) -> Triple(1L.shl(20), "MiB", 1)
            bytes >= 1L.shl(10) -> Triple(1L.shl(10), "KiB", 1)
            else -> return "$bytes B"
        }
        val number = NumberFormat.getNumberInstance(locale).apply {
            isGroupingUsed = false
            maximumFractionDigits = digits
            minimumFractionDigits = 0
        }
        return "${number.format(bytes.toDouble() / divisor)} $unit"
    }
}
