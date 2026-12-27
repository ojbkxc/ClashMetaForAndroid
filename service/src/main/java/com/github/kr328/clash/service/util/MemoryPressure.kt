package com.github.kr328.clash.service.util

import android.content.ComponentCallbacks2

/** UI-hidden and moderate-running events alone are not critical memory pressure. */
@Suppress("DEPRECATION")
internal fun shouldReclaimForMemoryPressure(level: Int): Boolean = when (level) {
    ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW,
    ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL,
    ComponentCallbacks2.TRIM_MEMORY_BACKGROUND,
    ComponentCallbacks2.TRIM_MEMORY_MODERATE,
    ComponentCallbacks2.TRIM_MEMORY_COMPLETE -> true
    else -> false
}
