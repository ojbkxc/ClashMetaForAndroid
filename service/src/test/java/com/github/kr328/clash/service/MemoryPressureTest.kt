package com.github.kr328.clash.service

import android.content.ComponentCallbacks2
import com.github.kr328.clash.service.util.shouldReclaimForMemoryPressure
import org.junit.Assert.*
import org.junit.Test

@Suppress("DEPRECATION")
class MemoryPressureTest {
    @Test fun uiHiddenDoesNotRequestAFullGoCollection() {
        assertFalse(shouldReclaimForMemoryPressure(ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN))
        assertFalse(shouldReclaimForMemoryPressure(ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE))
    }

    @Test fun pressureCallbacksStillRequestCollection() {
        listOf(
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW,
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL,
            ComponentCallbacks2.TRIM_MEMORY_BACKGROUND,
            ComponentCallbacks2.TRIM_MEMORY_MODERATE,
            ComponentCallbacks2.TRIM_MEMORY_COMPLETE,
        ).forEach { assertTrue(shouldReclaimForMemoryPressure(it)) }
    }
}
