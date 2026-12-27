package com.github.kr328.clash.v2board

import org.junit.Assert.*
import org.junit.Test
import javax.crypto.spec.SecretKeySpec

class SessionCipherTest {
    private val key = SecretKeySpec(ByteArray(32) { it.toByte() }, "AES")
    private val plain = "fixture-auth-token;https://example.invalid".toByteArray()

    @Test fun roundTripAndFreshIv() {
        val one = SessionCipher.seal(key, plain)
        val two = SessionCipher.seal(key, plain)
        assertFalse(one.contentEquals(two))
        assertArrayEquals(plain, SessionCipher.open(key, one))
        assertArrayEquals(plain, SessionCipher.open(key, two))
        assertFalse(one.toString(Charsets.UTF_8).contains("fixture-auth-token"))
    }

    @Test fun rejectTamperWrongKeyVersionAndTruncation() {
        val sealed = SessionCipher.seal(key, plain)
        for (bad in listOf(sealed.copyOf().apply { this[lastIndex] = (this[lastIndex].toInt() xor 1).toByte() },
            sealed.copyOf().apply { this[0] = 2 }, sealed.copyOf(14))) {
            assertTrue(runCatching { SessionCipher.open(key, bad) }.isFailure)
        }
        val wrong = SecretKeySpec(ByteArray(32) { 42 }, "AES")
        assertTrue(runCatching { SessionCipher.open(wrong, sealed) }.isFailure)
    }
}
