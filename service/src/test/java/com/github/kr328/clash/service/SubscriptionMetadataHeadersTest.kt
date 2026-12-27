package com.github.kr328.clash.service

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class SubscriptionMetadataHeadersTest {
    @Test fun preservesRealZeroAndRejectsOverflowOrConflictingValues() {
        val result = SubscriptionMeta.parseHeaders(
            listOf("upload=0; download=10.9; total=999999999999999999999; expire=9223372036854775807",
                "UPLOAD=0; download=11; unknown=secret"),
            listOf("24", "12")
        )
        assertEquals(0L, result.upload)
        assertNull(result.download)
        assertNull(result.total)
        assertNull(result.expire)
        assertNull(result.updateIntervalHours)
        assertTrue(result.hasValues)
    }

    @Test fun oneHeadOnlyWhenPrimaryHeadersWereAbsent() = runBlocking {
        var heads = 0
        val primary = SubscriptionMeta.parse("upload=0;total=100", null)
        suspend fun head() = SubscriptionMeta.parse("total=999", null).also { heads++ }
        assertEquals(primary, selectSubscriptionMetadata(true, primary) { head() })
        assertNull(selectSubscriptionMetadata(true, null) { head() })
        assertEquals(0, heads)
        assertEquals(999L, selectSubscriptionMetadata(false, null) { head() }?.total)
        assertEquals(1, heads)
    }

    @Test fun parsesTrustedSecondsAndLeavesMissingFieldsUnknown() {
        val result = SubscriptionMeta.parse("expire=1700000000;download=98.2", "6")
        assertEquals(1700000000000L, result.expire)
        assertEquals(98L, result.download)
        assertNull(result.upload)
        assertNull(result.total)
        assertEquals(6L, result.updateIntervalHours)
        assertFalse(SubscriptionMeta.parse(null, null).hasValues)
    }
}
