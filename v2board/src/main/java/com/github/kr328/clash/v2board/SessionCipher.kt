package com.github.kr328.clash.v2board

import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** AEAD with a fresh provider-generated IV; only the versioned ciphertext is persistent. */
internal object SessionCipher {
    private const val IV_SIZE = 12
    private const val TAG_SIZE = 16
    private const val MAX_PLAINTEXT = 96 * 1024
    private val aad = "lxseek-v2board-session-v1".toByteArray(Charsets.UTF_8)

    fun seal(key: SecretKey, plain: ByteArray): ByteArray {
        require(plain.isNotEmpty() && plain.size <= MAX_PLAINTEXT)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        require(cipher.iv.size == IV_SIZE)
        cipher.updateAAD(aad)
        return byteArrayOf(1) + cipher.iv + cipher.doFinal(plain)
    }

    fun open(key: SecretKey, sealed: ByteArray): ByteArray {
        require(sealed.size in (1 + IV_SIZE + TAG_SIZE + 1)..(1 + IV_SIZE + TAG_SIZE + MAX_PLAINTEXT))
        require(sealed[0] == 1.toByte())
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_SIZE * 8, sealed.copyOfRange(1, 1 + IV_SIZE)))
        cipher.updateAAD(aad)
        return cipher.doFinal(sealed, 1 + IV_SIZE, sealed.size - 1 - IV_SIZE)
    }
}
