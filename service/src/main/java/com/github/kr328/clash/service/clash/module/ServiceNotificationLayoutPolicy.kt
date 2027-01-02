package com.github.kr328.clash.service.clash.module

/** Unknown width (0) uses native content to avoid guessing a custom layout. */
internal fun useCompactNotification(screenWidthDp: Int, fontScale: Float): Boolean =
    screenWidthDp >= 320 && fontScale.isFinite() && fontScale in 0.8f..1.5f
