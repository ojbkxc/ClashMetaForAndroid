package com.github.kr328.clash.design.util

import android.content.Context
import android.text.SpannableString
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.ProfileExpiryPresentation

/**
 * Keep expiry and last update on one compact line when they fit. A localized
 * expiry label carries meaning even without color; the update receipt remains
 * neutral. Text wraps naturally at narrow and large-font widths.
 */
fun profileCardDates(expire: Long, updatedAt: Long, now: Long, context: Context,
                     updateRequested: Boolean = false): CharSequence {
    val updated = when {
        updateRequested -> context.getString(R.string.profile_ui_waiting_update)
        updatedAt > 0L -> context.getString(R.string.profile_ui_updated, (now - updatedAt).elapsedIntervalString(context))
        else -> context.getString(R.string.profile_ui_never_updated)
    }
    val expiry = ProfileExpiryPresentation.from(expire, now)
    if (expiry == ProfileExpiryPresentation.Unknown) return updated

    val date = context.getString(R.string.profile_expire_format, expire.toDateOnlyStr())
    val (expires, colorAttr) = when (expiry) {
        ProfileExpiryPresentation.Soon -> context.getString(R.string.profile_ui_expires_soon, date) to R.attr.colorStatusWarning
        ProfileExpiryPresentation.Expired -> context.getString(R.string.profile_ui_expiry_passed, date) to R.attr.colorStatusError
        else -> date to null
    }
    val summary = context.getString(R.string.profile_ui_date_summary, expires, updated)
    val start = summary.indexOf(expires)
    if (colorAttr == null || start < 0) return summary
    return SpannableString(summary).apply {
        setSpan(ForegroundColorSpan(context.resolveThemedColor(colorAttr)), start,
            start + expires.length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
    }
}
