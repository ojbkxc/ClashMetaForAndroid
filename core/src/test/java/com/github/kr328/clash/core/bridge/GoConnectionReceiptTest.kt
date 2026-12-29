package com.github.kr328.clash.core.bridge

import org.junit.Assert.*
import org.junit.Test

class GoConnectionReceiptTest {
    @Test fun rustAndMainThreadNeverCallGoNative() {
        var calls = 0
        val supplier = { calls++; "fixture".encodeToByteArray() }
        assertNull(GoConnectionReceipt.read("rust", false, supplier))
        assertNull(GoConnectionReceipt.read("unknown", false, supplier))
        assertNull(GoConnectionReceipt.read("go", true, supplier))
        assertEquals(0, calls)
        assertEquals("fixture", GoConnectionReceipt.read("go", false, supplier))
        assertEquals(1, calls)
    }

    @Test fun exactUtf8AndSizeBounds() {
        val actual = """{"scope":"active","entries":[{"chain":{"hops":["线路😀"]}}]}"""
        assertEquals(actual, GoConnectionReceipt.read("go", false) { actual.encodeToByteArray() })
        assertNull(GoConnectionReceipt.read("go", false) { byteArrayOf(0xff.toByte()) })
        assertNull(GoConnectionReceipt.read("go", false) { ByteArray(0) })
        assertNull(GoConnectionReceipt.read("go", false) { ByteArray(8 * 1024 * 1024 + 1) })
    }

    @Test fun failureDoesNotInventAnEmptyConnectionList() {
        assertNull(GoConnectionReceipt.read("go", false) { null })
        assertNull(GoConnectionReceipt.read("go", false) { throw UnsatisfiedLinkError("fixture") })
        assertNull(GoConnectionReceipt.read("go", false) { throw IllegalStateException("fixture") })
        val expected = java.util.concurrent.CancellationException("fixture")
        val thrown = runCatching { GoConnectionReceipt.read("go", false) { throw expected } }.exceptionOrNull()
        assertSame(expected, thrown)
    }
}
