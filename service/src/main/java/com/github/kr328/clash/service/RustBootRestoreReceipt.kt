package com.github.kr328.clash.service

import java.io.File
import java.io.RandomAccessFile
import java.security.MessageDigest
import java.util.UUID

/**
 * Preview-only readiness receipt. It is not a profile, preference or permission.
 * The same installation can restore after a successful VPN; another signed APK
 * (even the same version code) requires a fresh deliberate connection.
 *
 * Keep a stable inode and bound every read. A pending session cannot restore.
 * The OS file lock also prevents a late ready callback recreating a receipt
 * explicitly cleared from the UI process.
 */
internal class RustBootRestoreReceipt(
    directory: File,
    pureRust: Boolean,
    private val identity: () -> String?,
) {
    private val file = directory.resolve(if (pureRust) "rust-service-running-pure.receipt" else "rust-service-running-hybrid.receipt")

    fun begin(): String? = locked(create = true) { handle ->
        // Clear the former ready state even if package identity lookup fails.
        handle.setLength(0)
        handle.fd.sync()
        val installation = identity()?.takeIf(digest::matches) ?: return@locked null
        val token = UUID.randomUUID().toString()
        write(handle, Record(installation, token, false))
        token
    }

    fun ready(): Boolean = locked(create = false) { handle ->
        val installation = identity()?.takeIf(digest::matches) ?: return@locked false
        read(handle)?.let { it.installation == installation && it.ready } == true
    } == true

    fun markReady(token: String?) = transition(token, true)
    fun invalidate(token: String?) = transition(token, false)

    fun clear() {
        locked(create = false) { handle ->
            handle.setLength(0)
            handle.fd.sync()
        }
    }

    private fun transition(token: String?, ready: Boolean) {
        if (token == null) return
        locked(create = false) { handle ->
            val previous = read(handle) ?: return@locked
            if (previous.token != token || previous.ready == ready) return@locked
            // Promotion requires the current exact installation. Invalidating
            // a known session must still work if package metadata is unavailable.
            if (ready && previous.installation != identity()?.takeIf(digest::matches)) return@locked
            write(handle, previous.copy(ready = ready))
        }
    }

    private data class Record(val installation: String, val token: String, val ready: Boolean)

    private fun read(handle: RandomAccessFile): Record? {
        val length = handle.length()
        if (length !in 1L..MAX_BYTES.toLong()) return null
        val bytes = ByteArray(length.toInt())
        handle.seek(0)
        handle.readFully(bytes)
        val text = bytes.toString(Charsets.US_ASCII)
        val match = recordPattern.matchEntire(text) ?: return null
        return Record(match.groupValues[2], match.groupValues[3], match.groupValues[1] == "ready")
    }

    private fun write(handle: RandomAccessFile, value: Record) {
        val phase = if (value.ready) "ready" else "pending"
        val bytes = "$phase:${value.installation}:${value.token}\n".toByteArray(Charsets.US_ASCII)
        check(bytes.size <= MAX_BYTES)
        handle.setLength(0)
        handle.seek(0)
        handle.write(bytes)
        handle.fd.sync()
    }

    private fun <T> locked(create: Boolean, operation: (RandomAccessFile) -> T): T? =
        synchronized(processLock) {
            if (!create && !file.isFile) return@synchronized null
            runCatching {
                RandomAccessFile(file, "rw").use { handle ->
                    handle.channel.lock().use { operation(handle) }
                }
            }.getOrNull()
        }

    companion object {
        private const val MAX_BYTES = 128
        private val processLock = Any()
        private val digest = Regex("[0-9a-f]{64}")
        private val recordPattern = Regex("(ready|pending):([0-9a-f]{64}):([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\\n")

        fun installationIdentity(pureRust: Boolean, code: Int, updatedAt: Long, sourceDir: String?): String? {
            if (code <= 0 || updatedAt <= 0 || sourceDir.isNullOrBlank() || sourceDir.length > 4096 ||
                sourceDir.any(Char::isISOControl)) return null
            val packaging = if (pureRust) "rust-pure" else "rust-hybrid"
            return MessageDigest.getInstance("SHA-256")
                .digest("$packaging\u0000$code\u0000$updatedAt\u0000$sourceDir".toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it.toInt() and 255) }
        }
    }
}
