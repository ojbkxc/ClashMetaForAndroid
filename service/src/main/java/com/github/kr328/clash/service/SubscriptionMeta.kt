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
    companion object {
        fun parse(userInfo: String?, interval: String?): SubscriptionMeta {
            val fields = mutableMapOf<String, Long>()
            for (entry in userInfo.orEmpty().split(';')) {
                val key = entry.substringBefore('=').trim().lowercase()
                val raw = entry.substringAfter('=', "").trim()
                val decimal = raw.substringAfter('.', "0")
                if (decimal.isEmpty() || !decimal.all { it in '0'..'9' }) continue
                val value = raw.substringBefore('.').toLongOrNull() ?: continue
                if (value >= 0) fields[key] = value
            }
            return SubscriptionMeta(
                fields["upload"], fields["download"], fields["total"],
                fields["expire"]?.let { TimeUnit.SECONDS.toMillis(it) },
                interval?.trim()?.toLongOrNull()?.takeIf { it >= 0 },
            )
        }
    }
}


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
