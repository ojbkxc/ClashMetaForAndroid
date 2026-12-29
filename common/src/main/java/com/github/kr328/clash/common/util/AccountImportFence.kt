package com.github.kr328.clash.common.util

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.RandomAccessFile
import java.nio.channels.FileLock
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean

/** A marker alone never authorizes import: the issuing app process must still
 * own the independent live lease. A dead process or failed marker cleanup
 * cannot leave a reusable authorization. Only opaque UUID + digest are stored. */
object AccountImportFence {
    private const val FILE = ".account-import-fence-v1"
    private const val LEASE = ".account-import-lease-v2"
    private val generationPattern = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
    private const val MARKER_LENGTH = 101

    // Do not open a second descriptor on a file we already locked in this
    // process: on POSIX closing it can release the first descriptor's lock.
    // AtomicBoolean is not thread-owned and may span a suspended Room transaction.
    private val gate = AtomicBoolean(false)
    private data class Owned(val directory: String, val handle: RandomAccessFile, val lock: FileLock)
    private val leaseGuard = Any()
    private var owned: Owned? = null

    fun digest(text: String): String = MessageDigest.getInstance("SHA-256")
        .digest(text.toByteArray(Charsets.UTF_8)).joinToString("") {
            (it.toInt() and 255).toString(16).padStart(2, '0')
        }

    private class Gate(val handle: RandomAccessFile, val lock: FileLock) {
        fun close() {
            try { lock.release() } catch (_: Exception) { }
            try { handle.close() } catch (_: Exception) { }
            gate.set(false)
        }
    }

    private fun tryGate(directory: File): Gate? {
        if (!gate.compareAndSet(false, true)) return null
        var handle: RandomAccessFile? = null
        try {
            handle = RandomAccessFile(File(directory, FILE), "rw")
            val lock = handle.channel.tryLock()
            if (lock != null) return Gate(handle, lock)
        } catch (_: Exception) { }
        try { handle?.close() } catch (_: Exception) { }
        gate.set(false)
        return null
    }

    private fun marker(generation: String, source: String) =
        if (generationPattern.matches(generation)) "${generation}:${digest(source)}" else null

    // No unrelated descriptor to a locally-owned lease is opened. When the
    // owner is elsewhere, exclusive tryLock failure proves it is still alive.
    private fun leaseAlive(directory: File): Boolean? = synchronized(leaseGuard) {
        val path = directory.absolutePath
        val local = owned
        if (local != null && local.directory == path)
            return@synchronized local.lock.isValid && local.handle.channel.isOpen
        try {
            RandomAccessFile(File(directory, LEASE), "rw").use { handle ->
                val lock = handle.channel.tryLock()
                if (lock == null) true else { lock.release(); false }
            }
        } catch (_: Exception) { null }
    }

    // Drop the live proof first, even when a receiver is already committing or
    // the marker is inaccessible. A stale marker is deliberately never enough.
    private fun dropLease(directory: File): Boolean = synchronized(leaseGuard) {
        val local = owned ?: return@synchronized true
        if (local.directory != directory.absolutePath) return@synchronized false
        try { local.lock.release() } catch (_: Exception) { }
        try { local.handle.close() } catch (_: Exception) { }
        if (local.handle.channel.isOpen || local.lock.isValid) return@synchronized false
        owned = null
        true
    }

    fun issue(directory: File, source: String): String? {
        if (!revoke(directory)) return null
        val generation = UUID.randomUUID().toString()
        val value = marker(generation, source) ?: return null
        val transaction = tryGate(directory) ?: return null
        try {
            if (leaseAlive(directory) != false) return null
            // Publish the exact marker before acquiring the new lease; never
            // make an older generation valid merely by reopening a lease.
            transaction.handle.setLength(0)
            transaction.handle.write(value.toByteArray(Charsets.US_ASCII))
            transaction.handle.fd.sync()
            val acquired = synchronized(leaseGuard) {
                if (owned != null) false else {
                    val handle = RandomAccessFile(File(directory, LEASE), "rw")
                    try {
                        val lock = handle.channel.tryLock()
                        if (lock == null) { handle.close(); false }
                        else { owned = Owned(directory.absolutePath, handle, lock); true }
                    } catch (error: Exception) {
                        try { handle.close() } catch (_: Exception) { }
                        false
                    }
                }
            }
            return generation.takeIf { acquired }
        } catch (_: Exception) {
            return null
        } finally { transaction.close() }
    }

    /** Never wait for a running import on the UI thread. If a commit has
     * already begun, invalidate its lease and require the caller to retry
     * the account transition after that transaction drains. */
    fun revoke(directory: File): Boolean {
        val closed = dropLease(directory)
        val transaction = tryGate(directory) ?: return false
        try {
            // The old marker can remain if storage is unavailable, but it is
            // inert without the live lease. Do not pretend revocation worked
            // if the lease could not be closed or another owner still holds it.
            if (!closed) {
                // If local lease release failed, also invalidate its marker
                // while no commit can run. Still report a failed transition.
                try { transaction.handle.setLength(0); transaction.handle.fd.sync() } catch (_: Exception) { }
                return false
            }
            return leaseAlive(directory) == false
        } finally { transaction.close() }
    }

    private fun current(directory: File, handle: RandomAccessFile, expected: String): Boolean {
        return try {
            if (handle.length() != MARKER_LENGTH.toLong()) return false
            val bytes = ByteArray(MARKER_LENGTH)
            handle.seek(0)
            handle.readFully(bytes)
            String(bytes, Charsets.US_ASCII) == expected && leaseAlive(directory) == true
        } catch (_: Exception) { false }
    }

    fun matches(directory: File, generation: String, source: String): Boolean {
        val value = marker(generation, source) ?: return false
        val transaction = tryGate(directory) ?: return false
        return try { current(directory, transaction.handle, value) } finally { transaction.close() }
    }

    /** Last verification and persistence are one transaction under the same
     * process-independent lock. Body may suspend; no JVM monitor is held.
     * Network/download/validation must precede this method. Body errors
     * propagate so ProfileStorage retains its normal rollback semantics. */
    suspend fun commitIfCurrent(
        directory: File, generation: String, source: String, commit: suspend () -> Unit
    ): Boolean = withContext(Dispatchers.IO) {
        val value = marker(generation, source) ?: return@withContext false
        val transaction = tryGate(directory) ?: return@withContext false
        try {
            if (!current(directory, transaction.handle, value)) false else {
                commit()
                true
            }
        } finally { transaction.close() }
    }

    fun activateIfCurrent(directory: File, generation: String, source: String, activate: () -> Unit): Boolean {
        val value = marker(generation, source) ?: return false
        val transaction = tryGate(directory) ?: return false
        return try {
            if (!current(directory, transaction.handle, value)) false else {
                activate()
                true
            }
        } finally { transaction.close() }
    }
}
