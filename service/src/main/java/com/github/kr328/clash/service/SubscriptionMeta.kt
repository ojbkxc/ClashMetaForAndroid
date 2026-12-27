package com.github.kr328.clash.service

import com.github.kr328.clash.service.data.Imported
import com.github.kr328.clash.service.data.Pending
import java.util.concurrent.TimeUnit

/** Absent fields retain the last valid values. Explicit zero resets a field. */
data class SubscriptionMeta(
    val upload: Long?,
    val download: Long?,
    val total: Long?,
    val expire: Long?,
    val updateIntervalHours: Long?,
) {
    val hasValues: Boolean
        get() = upload != null || download != null || total != null || expire != null || updateIntervalHours != null

    companion object {
        fun parse(userInfo: String?, interval: String?): SubscriptionMeta =
            parseHeaders(listOfNotNull(userInfo), listOfNotNull(interval))

        private fun number(input: String, fractional: Boolean): Long? {
            val raw = input.trim()
            val whole = raw.substringBefore('.')
            val fraction = raw.substringAfter('.', "")
            if (whole.isEmpty() || !whole.all { it in '0'..'9' }) return null
            if ('.' in raw && (!fractional || fraction.isEmpty() || !fraction.all { it in '0'..'9' })) return null
            return whole.toLongOrNull()
        }

        /** Multiple equivalent values are fine; conflicting valid values are unknown,
         * not arbitrarily selected from repeated proxy/CDN headers. */
        fun parseHeaders(userInfo: List<String>, intervals: List<String>): SubscriptionMeta {
            val fields = mutableMapOf<String, MutableSet<Long>>()
            for (entry in userInfo.flatMap { it.split(';') }) {
                val key = entry.substringBefore('=').trim().lowercase(java.util.Locale.ROOT)
                if (key !in setOf("upload", "download", "total", "expire")) continue
                val value = number(entry.substringAfter('=', ""), fractional = true) ?: continue
                if (key == "expire" && value > Long.MAX_VALUE / 1000L) continue
                fields.getOrPut(key) { mutableSetOf() }.add(value)
            }
            return SubscriptionMeta(
                fields["upload"]?.singleOrNull(), fields["download"]?.singleOrNull(), fields["total"]?.singleOrNull(),
                fields["expire"]?.singleOrNull()?.let { TimeUnit.SECONDS.toMillis(it) },
                intervals.mapNotNull { number(it, fractional = false) }.distinct().singleOrNull(),
            )
        }
    }
}


/** A malformed/conflicting primary header is not authority to retry a
 * request and arbitrarily replace it with a different snapshot. */
internal suspend fun selectSubscriptionMetadata(primaryHeaderPresent: Boolean, primary: SubscriptionMeta?,
    head: suspend () -> SubscriptionMeta?): SubscriptionMeta? =
    if (primaryHeaderPresent) primary?.takeIf { it.hasValues } else head()

/** The validated draft, not the provider header, owns the type and user's auto-update choice. */
fun Pending.toInstalled(old: Imported?, meta: SubscriptionMeta?, now: Long = System.currentTimeMillis()): Imported {
    val previousUsage = old?.takeIf { it.uuid == uuid && it.source == source }
    return Imported(
        uuid, name, type, source, interval,
        meta?.upload ?: previousUsage?.upload ?: 0L,
        meta?.download ?: previousUsage?.download ?: 0L,
        meta?.total ?: previousUsage?.total ?: 0L,
        meta?.expire ?: previousUsage?.expire ?: 0L,
        old?.takeIf { it.uuid == uuid }?.createdAt ?: now,
    )
}
