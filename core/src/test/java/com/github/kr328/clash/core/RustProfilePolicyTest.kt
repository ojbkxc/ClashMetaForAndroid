package com.github.kr328.clash.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class RustProfilePolicyTest {
    @Test fun onlyExactModeMayBeInherited() {
        assertEquals("", RustProfile.checkedMode("{}"))
        assertEquals("rule", RustProfile.checkedMode("""{"mode":"rule"}"""))
        assertEquals("global", RustProfile.checkedMode("""{"mode":"global"}"""))
        for (rejected in listOf("""{"mode":"direct"}""", """{"mode":null}""",
            """{"dns":{"enable":false}}""", """{"mode":"rule","port":1}""", "null", "{")) {
            assertThrows(IllegalArgumentException::class.java) { RustProfile.checkedMode(rejected) }
        }
    }

    @Test fun speedUsesRealDeltasAndResetsWithSession() {
        RustTraffic.reset()
        assertEquals(0L, RustTraffic.sample(10L to 20L, 0))
        assertEquals((25L shl 32) or 50L, RustTraffic.sample(60L to 120L, 2000))
        assertEquals(0L, RustTraffic.sample(70L to 130L, 2000))
        assertEquals((20L shl 32) or 20L, RustTraffic.sample(80L to 140L, 3000))
        RustTraffic.reset()
        assertEquals(0L, RustTraffic.sample(0L to 0L, 4000))
        assertEquals(((1L shl 30 or 200L) shl 32) or 1L, RustTraffic.pack(2048L to 1L))
    }
}
