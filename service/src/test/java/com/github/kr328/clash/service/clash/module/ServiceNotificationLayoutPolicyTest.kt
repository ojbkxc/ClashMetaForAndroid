package com.github.kr328.clash.service.clash.module

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServiceNotificationLayoutPolicyTest {
    @Test
    fun compactFitsOrdinaryPhoneAndModerateFontScale() {
        listOf(320, 360, 393, 412).forEach { width ->
            listOf(1f, 1.3f, 1.5f).forEach { scale ->
                assertTrue(useCompactNotification(width, scale))
            }
        }
    }

    @Test
    fun nativeTemplateRetainedForNarrowOrAccessibilityExtremes() {
        assertFalse(useCompactNotification(319, 1f))
        assertFalse(useCompactNotification(0, 1f))
        assertFalse(useCompactNotification(360, 1.6f))
        assertFalse(useCompactNotification(360, Float.NaN))
        assertFalse(useCompactNotification(360, Float.POSITIVE_INFINITY))
        assertFalse(useCompactNotification(360, 0f))
    }
}
