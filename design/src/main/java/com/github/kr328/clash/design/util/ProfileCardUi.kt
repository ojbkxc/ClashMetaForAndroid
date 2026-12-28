package com.github.kr328.clash.design.util

import android.content.Context
import com.github.kr328.clash.design.R

/**
 * Keep expiry and last update on one compact line when they fit. Let the TextView
 * wrap naturally when a language, screen width, or enlarged font requires it.
 */
fun profileCardDates(expire: Long, updatedAt: Long, now: Long, context: Context): String {
    val updated = if (updatedAt > 0L) {
        context.getString(R.string.profile_ui_updated, (now - updatedAt).elapsedIntervalString(context))
    } else {
        context.getString(R.string.profile_ui_never_updated)
    }
    return if (expire > 0L) {
        val expires = context.getString(R.string.profile_expire_format, expire.toDateOnlyStr())
        context.getString(R.string.profile_ui_date_summary, expires, updated)
    } else {
        updated
    }
}
