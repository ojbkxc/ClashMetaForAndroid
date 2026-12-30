package com.github.kr328.clash.service.traffic

import java.io.Closeable
import java.io.File
import java.io.RandomAccessFile
import java.nio.channels.FileLock

/** Stable private lock inode, never unlink/recreate while any process may own it.
 * Pure host fixture can verify contention without Android runtime or real profile. */
internal class TrafficHistoryFileLease private constructor(
    private val file: RandomAccessFile, private val lock: FileLock,
) : Closeable {
    companion object {
        fun tryAcquire(directory: File): TrafficHistoryFileLease? {
            if (!directory.isDirectory && !directory.mkdirs()) return null
            val path = File(directory, ".owner.lock")
            if (directory.canonicalFile != directory.absoluteFile || path.canonicalFile != path.absoluteFile)
                return null
            val file = try { RandomAccessFile(path, "rw") } catch (_: Exception) { return null }
            return try {
                val lock = file.channel.tryLock()
                if (lock == null) { file.close(); null } else TrafficHistoryFileLease(file, lock)
            } catch (_: Exception) { file.close(); null }
        }
    }
    override fun close() { try { lock.release() } finally { file.close() } }
}
